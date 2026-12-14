//! GitHub 연동: 이 PC 에 로그인된 `gh` 로 빌드 상태를 읽고 빌드를 시작하며,
//! 빌드된 비공개 이미지(ghcr.io)를 클러스터에 배포한다.
//! 사용자 입력(저장소·앱 이름·포트)은 여기서 한 번 더 형식을 검사한 뒤에만 스크립트에 들어간다.

use super::kubernetes::{HEADER, KUBECTL};

/// 빌드를 시작할 워크플로 파일 이름(저장소의 .github/workflows/ 아래).
pub const WORKFLOW_FILE: &str = "build.yml";
/// 클러스터에 만드는 이미지 받기용 Secret 이름.
pub const PULL_SECRET: &str = "ghcr-pull";

/// `소유자/저장소` 형식만 허용한다.
pub fn valid_repo(input: &str) -> Option<String> {
    let repo = input.trim();
    let (owner, name) = repo.split_once('/')?;
    let word = |s: &str, max: usize| {
        !s.is_empty()
            && s.len() <= max
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let ok = word(owner, 39)
        && word(name, 100)
        && !owner.starts_with('-')
        && !matches!(name, "." | "..")
        && !name.contains('/');
    ok.then(|| repo.to_string())
}

pub fn owner_of(repo: &str) -> &str {
    repo.split_once('/').map_or(repo, |(owner, _)| owner)
}

pub fn name_of(repo: &str) -> &str {
    repo.split_once('/').map_or(repo, |(_, name)| name)
}

/// ghcr.io 이미지 이름(소문자여야 한다).
pub fn image_of(repo: &str) -> String {
    format!("ghcr.io/{}", repo.to_lowercase())
}

/// 저장소 이름에서 만든 기본 앱 이름(Kubernetes 이름 규칙).
pub fn default_app_name(repo: &str) -> String {
    let mut name: String = name_of(repo)
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .collect();
    name = name.trim_matches('-').chars().take(40).collect();
    if name.is_empty() || !name.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        name.insert(0, 'a');
    }
    name
}

#[derive(Clone, Debug, PartialEq)]
pub struct GhRun {
    pub id: u64,
    pub title: String,
    pub sha: String,
    pub status: String,
    pub conclusion: String,
    pub created: String,
    pub url: String,
}

/// 최근 빌드 6개를 JSON 한 줄로 읽는다.
pub fn runs_script(repo: &str) -> Option<String> {
    let repo = valid_repo(repo)?;
    Some(format!(
        "gh run list -R {repo} --limit 6 --json databaseId,status,conclusion,displayTitle,headSha,createdAt,url 2>&1\n"
    ))
}

/// `runs_script` 의 출력을 읽는다. JSON 이 아니면 그 출력 자체를 오류 문장으로 돌려준다.
pub fn parse_runs(output: &str) -> Result<Vec<GhRun>, String> {
    let json_line = output.lines().map(str::trim).find(|l| l.starts_with('['));
    let Some(line) = json_line else {
        let message = output.trim();
        return Err(if message.is_empty() {
            "gh 가 아무것도 돌려주지 않았습니다.".to_string()
        } else {
            message.chars().take(300).collect()
        });
    };
    let value: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_string()
    };
    Ok(value
        .as_array()
        .map(|runs| {
            runs.iter()
                .map(|r| GhRun {
                    id: r.get("databaseId").and_then(|x| x.as_u64()).unwrap_or(0),
                    title: text(r, "displayTitle"),
                    sha: text(r, "headSha"),
                    status: text(r, "status"),
                    conclusion: text(r, "conclusion"),
                    created: text(r, "createdAt"),
                    url: text(r, "url"),
                })
                .collect()
        })
        .unwrap_or_default())
}

/// 빌드 워크플로를 수동으로 시작한다.
pub fn trigger_script(repo: &str) -> Option<String> {
    let repo = valid_repo(repo)?;
    Some(format!(
        "set -e\nPS4='$ '\nset -x\ngh workflow run {WORKFLOW_FILE} -R {repo}\n"
    ))
}

/// `gh auth status` 출력에 이미지 읽기 권한이 있는가.
pub fn has_read_packages(auth_status: &str) -> bool {
    auth_status.contains("read:packages") || auth_status.contains("write:packages")
}

/// `gh auth token` 출력이 토큰 모양(영문·숫자·밑줄)일 때만 돌려준다.
pub fn clean_token(output: &str) -> Option<String> {
    let token = output.lines().map(str::trim).find(|l| !l.is_empty())?;
    let ok = (20..=255).contains(&token.len())
        && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then(|| token.to_string())
}

/// 비공개 이미지를 받아 Deployment 로 배포(또는 새 이미지로 갱신)하고 NodePort 를 알려 준다.
/// 토큰은 화면에 찍히지 않도록 추적(set -x)을 끈 상태에서만 쓴다.
pub fn deploy_script(
    app: &str,
    image: &str,
    owner: &str,
    token: &str,
    replicas: u32,
    port: u16,
) -> Option<String> {
    let safe_owner = owner
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    let safe_token = clean_token(token).is_some_and(|t| t == token);
    let safe_image = image.chars().all(|c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_' | '/' | ':')
    });
    if !(safe_owner && safe_token && safe_image && super::kubernetes::resource_name(app).is_some())
    {
        return None;
    }
    Some(format!(
        "{HEADER}{{ set +x; }} 2>/dev/null
echo '→ ghcr.io 인증 Secret({PULL_SECRET})을 만듭니다. 토큰은 화면에 표시하지 않습니다.'
{KUBECTL} create secret docker-registry {PULL_SECRET} --docker-server=ghcr.io --docker-username={owner} --docker-password='{token}' --dry-run=client -o yaml | {KUBECTL} apply -f - >/dev/null
set -x
{KUBECTL} apply -f - <<'YAML'
apiVersion: apps/v1
kind: Deployment
metadata:
  name: {app}
spec:
  replicas: {replicas}
  selector:
    matchLabels:
      app: {app}
  template:
    metadata:
      labels:
        app: {app}
    spec:
      imagePullSecrets:
        - name: {PULL_SECRET}
      containers:
        - name: {app}
          image: {image}:latest
          imagePullPolicy: Always
          ports:
            - containerPort: {port}
YAML
{KUBECTL} rollout restart deployment/{app}
{KUBECTL} rollout status deployment/{app} --timeout=240s
{KUBECTL} get svc {app} >/dev/null 2>&1 || {KUBECTL} expose deployment {app} --port={port} --type=NodePort
{{ set +x; }} 2>/dev/null
echo \"→ NodePort: $({KUBECTL} get svc {app} -o jsonpath='{{.spec.ports[0].nodePort}}')\"
"
    ))
}

/// 도커 노드에서 ghcr.io 의 비공개 이미지를 받아 컨테이너로 실행한다(이미 있으면 새 이미지로 교체).
/// 토큰은 화면에 찍히지 않게 추적을 끈 채 로그인에만 쓰고, 받은 뒤 로그아웃해서 노드에 남기지 않는다.
pub fn docker_run_script(
    name: &str,
    image: &str,
    owner: &str,
    token: &str,
    host_port: u16,
    container_port: u16,
) -> Option<String> {
    let safe_owner = !owner.is_empty()
        && owner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    let safe_token = clean_token(token).is_some_and(|t| t == token);
    let safe_image = image.chars().all(|c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_' | '/' | ':')
    });
    if !(safe_owner
        && safe_token
        && safe_image
        && super::docker::container_name(name).is_some_and(|n| n == name))
    {
        return None;
    }
    let docker_header = super::docker::HEADER;
    Some(format!(
        "{docker_header}{{ set +x; }} 2>/dev/null
echo '→ ghcr.io 에 로그인합니다. 토큰은 화면에 표시하지 않습니다.'
printf '%s' '{token}' | sudo docker login ghcr.io -u {owner} --password-stdin >/dev/null
set -x
sudo docker pull {image}:latest
sudo docker logout ghcr.io
sudo docker rm -f {name} >/dev/null 2>&1 || true
sudo docker run -d --name {name} --restart unless-stopped -p {host_port}:{container_port} {image}:latest
sudo docker ps --filter name={name}
"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_run_script_hides_the_token_and_logs_out() {
        let token = "gho_abcdefghijklmnopqrstuvwxyz0123456789";
        let script = docker_run_script("web", "ghcr.io/o/r", "o", token, 8080, 80).unwrap();
        let hide = script.find("set +x").unwrap();
        assert!(
            hide < script.find(token).unwrap(),
            "토큰은 추적을 끈 뒤에만 나온다"
        );
        assert!(script.contains("docker logout ghcr.io"));
        assert!(script.contains("-p 8080:80 ghcr.io/o/r:latest"));
        assert!(docker_run_script("web;id", "ghcr.io/o/r", "o", token, 1, 1).is_none());
        assert!(docker_run_script("web", "ghcr.io/o/r", "o", "bad token", 1, 1).is_none());
        let status = std::process::Command::new("bash")
            .args(["-n", "-c", &script])
            .status()
            .expect("bash");
        assert!(status.success());
    }

    #[test]
    fn repo_names_are_checked() {
        assert_eq!(
            valid_repo(" kr-arba-ai/cic-k8s-test ").as_deref(),
            Some("kr-arba-ai/cic-k8s-test")
        );
        assert!(valid_repo("a/b/c").is_none());
        assert!(valid_repo("a;id/b").is_none());
        assert!(valid_repo("-a/b").is_none());
        assert!(valid_repo("a/..").is_none());
        assert!(valid_repo("onlyname").is_none());
        assert_eq!(image_of("Kr-Arba/Test"), "ghcr.io/kr-arba/test");
        assert_eq!(default_app_name("o/My_App.v2"), "my-app-v2");
    }

    #[test]
    fn parses_runs_and_reports_errors() {
        let ok = r#"[{"databaseId":7,"status":"completed","conclusion":"success","displayTitle":"t","headSha":"abcdef123456","createdAt":"2026-12-09T00:37:43Z","url":"https://x"}]"#;
        let runs = parse_runs(ok).unwrap();
        assert_eq!(runs[0].id, 7);
        assert_eq!(runs[0].conclusion, "success");
        assert!(parse_runs("none of the git remotes").is_err());
        assert_eq!(parse_runs("[]").unwrap().len(), 0);
    }

    #[test]
    fn deploy_script_hides_token_and_rejects_bad_input() {
        let token = "gho_abcdefghijklmnopqrstuvwxyz0123456789";
        let script = deploy_script("web", "ghcr.io/o/r", "o", token, 2, 80).unwrap();
        // 토큰이 나오는 줄 앞에서 추적이 꺼져 있어야 한다
        let before = script.split(token).next().unwrap();
        let off = before
            .rfind("set +x")
            .expect("추적을 끄는 줄이 있어야 한다");
        assert!(
            before.rfind("set -x").is_none_or(|on| on < off),
            "토큰 앞에서 추적이 켜져 있으면 안 된다"
        );
        assert_eq!(script.matches(token).count(), 1);
        assert!(deploy_script("web", "ghcr.io/o/r", "o", "bad token;id", 2, 80).is_none());
        assert!(deploy_script("Web", "ghcr.io/o/r", "o", token, 2, 80).is_none());
        assert!(deploy_script("web", "x; id", "o", token, 2, 80).is_none());
    }

    #[test]
    fn deploy_script_is_valid_bash() {
        use std::io::Write;
        let token = "gho_abcdefghijklmnopqrstuvwxyz0123456789";
        let script = deploy_script("web", "ghcr.io/o/r", "o", token, 2, 80).unwrap();
        let Ok(mut child) = std::process::Command::new("bash")
            .arg("-n")
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            return;
        };
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success(), "bash 문법 오류:\n{script}");
    }

    #[test]
    fn scope_and_token_checks() {
        assert!(has_read_packages("Token scopes: 'repo', 'read:packages'"));
        assert!(!has_read_packages("Token scopes: 'repo', 'workflow'"));
        assert!(clean_token("gho_abcdefghijklmnopqrstuvwxyz\n").is_some());
        assert!(clean_token("short").is_none());
    }
}
