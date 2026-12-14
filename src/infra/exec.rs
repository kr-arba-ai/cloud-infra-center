//! 원격 실행. 스크립트는 인자가 아니라 **표준 입력**으로 넘겨 따옴표 문제를 피한다.

use std::path::PathBuf;
use std::{process::Stdio, sync::Arc};

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
};

/// 이 PC에서 직접 실행하는 단계(예: `gh`)를 가리키는 대상 이름.
pub const LOCAL_TARGET: &str = "local";

/// 실행 결과.
pub struct ExecOutput {
    pub exit_code: Option<i32>,
    /// 표준 출력과 표준 오류를 도착 순서대로 합친 텍스트
    pub text: String,
}

impl ExecOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }
}

/// 테스트에서 실제 SSH 대신 쓰는 가짜 실행기. 스크립트를 받아 출력 문자열을 돌려준다.
pub type MockFn = dyn Fn(&str, &str) -> String + Send + Sync;

#[derive(Clone)]
pub enum Executor {
    Ssh,
    Mock(Arc<MockFn>),
}

/// ssh가 항상 찍는 경고(양자내성 키교환 안내 등)는 로그에 넣지 않는다.
fn is_noise(line: &str) -> bool {
    line.starts_with("** ") || line.starts_with("Warning: Permanently added")
}

impl Executor {
    /// `target`(user@host)에서 `script`를 bash로 실행한다.
    /// 출력 줄은 도착하는 대로 `on_line` 으로 전달된다.
    /// `lab_vm` 이 true 이면 랩에서 수시로 만들고 지우는 VM이라 호스트 키를 기억하지 않는다
    /// (Floating IP가 재사용되면 같은 주소에 다른 키가 붙기 때문). 컨트롤러는 엄격하게 확인한다.
    pub async fn run(
        &self,
        target: &str,
        script: &str,
        lab_vm: bool,
        on_line: impl Fn(String) + Send + Sync + 'static,
    ) -> ExecOutput {
        match self {
            Executor::Mock(mock) => {
                let text = mock(target, script);
                for line in text.lines() {
                    on_line(line.to_string());
                }
                ExecOutput {
                    exit_code: Some(0),
                    text,
                }
            }
            Executor::Ssh => run_ssh(target, script, lab_vm, on_line).await,
        }
    }
}

/// 이 PC 에서 스크립트를 돌릴 bash. Windows 의 PowerShell 에서 띄우면 `bash` 가 PATH 에 없으므로
/// Git for Windows 의 bash 를 직접 찾는다(`git` 위치 → 기본 설치 폴더 순).
fn local_bash() -> PathBuf {
    if cfg!(windows) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let from_git = std::env::split_paths(&path)
            .filter(|dir| dir.join("git.exe").is_file())
            .filter_map(|dir| dir.parent().map(|root| root.join("bin").join("bash.exe")));
        let installed = ["ProgramFiles", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(std::env::var_os)
            .flat_map(|base| {
                let base = PathBuf::from(base);
                [base.join("Git"), base.join("Programs").join("Git")]
            })
            .map(|root| root.join("bin").join("bash.exe"));
        if let Some(found) = from_git.chain(installed).find(|bash| bash.is_file()) {
            return found;
        }
    }
    PathBuf::from("bash")
}

async fn run_ssh(
    target: &str,
    script: &str,
    lab_vm: bool,
    on_line: impl Fn(String) + Send + Sync + 'static,
) -> ExecOutput {
    let local = target == LOCAL_TARGET;
    let program = if local {
        local_bash()
    } else {
        PathBuf::from("ssh")
    };
    let mut command = Command::new(&program);
    if !local {
        command.args([
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=15",
        ]);
    }
    if local {
        // 이 PC 에서 실행: 추가 옵션 없음
    } else if lab_vm {
        let null_file = if cfg!(windows) { "NUL" } else { "/dev/null" };
        command.args([
            "-o",
            "StrictHostKeyChecking=no",
            "-o",
            &format!("UserKnownHostsFile={null_file}"),
            "-o",
            "LogLevel=ERROR",
        ]);
    } else {
        command.args(["-o", "StrictHostKeyChecking=accept-new"]);
    }
    let spawned = command
        .args(if local {
            vec!["-se"]
        } else {
            vec![target, "bash", "-se"]
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();

    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            let message = format!("{} 를 실행하지 못했습니다: {error}", program.display());
            on_line(message.clone());
            return ExecOutput {
                exit_code: None,
                text: message,
            };
        }
    };

    if let Some(mut stdin) = child.stdin.take() {
        let script = script.to_string();
        tokio::spawn(async move {
            let _ = stdin.write_all(script.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }

    // stdout / stderr 를 하나의 채널로 합쳐 도착 순서를 보존한다.
    let (sender, mut receiver) = mpsc::unbounded_channel::<String>();
    for stream in [
        child.stdout.take().map(|s| {
            Box::new(BufReader::new(s)) as Box<dyn tokio::io::AsyncBufRead + Send + Unpin>
        }),
        child.stderr.take().map(|s| {
            Box::new(BufReader::new(s)) as Box<dyn tokio::io::AsyncBufRead + Send + Unpin>
        }),
    ]
    .into_iter()
    .flatten()
    {
        let sender = sender.clone();
        tokio::spawn(async move {
            let mut lines = stream.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = sender.send(line);
            }
        });
    }
    drop(sender);

    let mut text = String::new();
    while let Some(line) = receiver.recv().await {
        if is_noise(&line) {
            continue;
        }
        text.push_str(&line);
        text.push('\n');
        on_line(line);
    }
    let status = child.wait().await.ok();
    ExecOutput {
        exit_code: status.and_then(|s| s.code()),
        text,
    }
}
