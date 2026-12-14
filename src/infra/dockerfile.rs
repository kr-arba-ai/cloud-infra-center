//! 저장소의 파일 구성을 보고 Dockerfile 초안을 만든다(저장소는 gh 로 읽는다).
//!
//! 초안일 뿐이라서 화면에서 고친 뒤 저장소에 넣는다.

use super::github;

/// 저장소에 넣을 빌드 워크플로 위치(이미지 빌드 → ghcr.io).
pub const WORKFLOW_PATH: &str = ".github/workflows/build.yml";

const WORKFLOW: &str = r#"name: build-image
on:
  push:
    branches: [main]
  workflow_dispatch:

permissions:
  contents: read
  packages: write

jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: 이미지 이름(소문자) 만들기
        run: echo "IMAGE=ghcr.io/${GITHUB_REPOSITORY,,}" >> "$GITHUB_ENV"
      - uses: docker/login-action@v3
        with:
          registry: ghcr.io
          username: ${{ github.actor }}
          password: ${{ secrets.GITHUB_TOKEN }}
      - uses: docker/build-push-action@v6
        with:
          context: .
          push: true
          tags: |
            ${{ env.IMAGE }}:latest
            ${{ env.IMAGE }}:${{ github.sha }}
"#;

const DOCKERIGNORE: &str = ".git\n.github\nnode_modules\ntarget\n__pycache__\n.env\n*.log\n";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Node,
    Rust,
    Python,
    Go,
    Static,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Node => "Node.js",
            Kind::Rust => "Rust",
            Kind::Python => "Python",
            Kind::Go => "Go",
            Kind::Static => "정적 HTML(nginx)",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Kind::Node => 3000,
            Kind::Rust | Kind::Go => 8080,
            Kind::Python => 8000,
            Kind::Static => 80,
        }
    }
}

/// 화면에 보여 주고 고칠 수 있게 들고 있는 초안.
#[derive(Clone, Debug)]
pub struct Draft {
    pub repo: String,
    pub label: String,
    pub dockerfile: String,
    pub port: u16,
}

/// 저장소 최상위 파일 이름들로 프로젝트 종류를 고른다.
pub fn detect(files: &[String]) -> Option<Kind> {
    let has = |name: &str| files.iter().any(|f| f == name);
    if has("package.json") {
        Some(Kind::Node)
    } else if has("Cargo.toml") {
        Some(Kind::Rust)
    } else if has("go.mod") {
        Some(Kind::Go)
    } else if has("requirements.txt") || has("pyproject.toml") {
        Some(Kind::Python)
    } else if has("index.html") {
        Some(Kind::Static)
    } else {
        None
    }
}

/// 최상위 파일 목록과 package.json·Cargo.toml 내용을 한 번에 읽는 gh 스크립트.
pub fn scan_script(repo: &str) -> Option<String> {
    let repo = github::valid_repo(repo)?;
    Some(format!(
        "gh api repos/{repo}/contents --jq '.[].name' 2>&1\necho '@@PKG'\ngh api repos/{repo}/contents/package.json --jq .content 2>/dev/null | base64 -d 2>/dev/null\necho\necho '@@CARGO'\ngh api repos/{repo}/contents/Cargo.toml --jq .content 2>/dev/null | base64 -d 2>/dev/null\n"
    ))
}

/// scan_script 출력에서 (파일 목록, package.json, Cargo.toml) 를 나눈다.
pub fn parse_scan(output: &str) -> (Vec<String>, String, String) {
    let (head, rest) = output.split_once("@@PKG").unwrap_or((output, ""));
    let (pkg, cargo) = rest.split_once("@@CARGO").unwrap_or((rest, ""));
    let files = head
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.contains(' '))
        .map(str::to_string)
        .collect();
    (files, pkg.to_string(), cargo.to_string())
}

fn safe_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 60
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn cargo_bin_name(cargo: &str) -> Option<String> {
    let mut in_package = false;
    for line in cargo.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package && line.starts_with("name") {
            let name = line.split('=').nth(1)?.trim().trim_matches('"').to_string();
            return safe_word(&name).then_some(name);
        }
    }
    None
}

/// 종류별 Dockerfile 초안과 앱이 듣는다고 가정한 포트.
pub fn suggest(kind: Kind, files: &[String], pkg: &str, cargo: &str) -> (String, u16) {
    let has = |name: &str| files.iter().any(|f| f == name);
    let port = kind.default_port();
    let text = match kind {
        Kind::Node => {
            let install = if has("package-lock.json") {
                "npm ci --omit=dev"
            } else {
                "npm install --omit=dev"
            };
            let cmd = if pkg.contains("\"start\"") {
                r#"["npm", "start"]"#
            } else if has("server.js") {
                r#"["node", "server.js"]"#
            } else if has("index.js") {
                r#"["node", "index.js"]"#
            } else {
                r#"["npm", "start"]"#
            };
            format!(
                "FROM node:22-alpine\nWORKDIR /app\nCOPY package*.json ./\nRUN {install}\nCOPY . .\nENV PORT={port}\nEXPOSE {port}\nCMD {cmd}\n"
            )
        }
        Kind::Rust => {
            let bin = cargo_bin_name(cargo).unwrap_or_else(|| "app".to_string());
            format!(
                "FROM rust:1 AS build\nWORKDIR /src\nCOPY . .\nRUN cargo build --release\n\nFROM debian:bookworm-slim\nCOPY --from=build /src/target/release/{bin} /usr/local/bin/{bin}\nEXPOSE {port}\nCMD [\"{bin}\"]\n"
            )
        }
        Kind::Python => {
            let main = ["app.py", "main.py", "server.py"]
                .into_iter()
                .find(|m| has(m))
                .unwrap_or("app.py");
            let install = if has("requirements.txt") {
                "COPY requirements.txt ./\nRUN pip install --no-cache-dir -r requirements.txt\n"
            } else {
                ""
            };
            format!(
                "FROM python:3.12-slim\nWORKDIR /app\n{install}COPY . .\nEXPOSE {port}\nCMD [\"python\", \"{main}\"]\n"
            )
        }
        Kind::Go => format!(
            "FROM golang:1 AS build\nWORKDIR /src\nCOPY . .\nRUN CGO_ENABLED=0 go build -o /out/app .\n\nFROM alpine:3\nCOPY --from=build /out/app /usr/local/bin/app\nEXPOSE {port}\nCMD [\"app\"]\n"
        ),
        Kind::Static => "FROM nginx:alpine\nCOPY . /usr/share/nginx/html\nEXPOSE 80\n".to_string(),
    };
    (text, port)
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Dockerfile 과 .dockerignore, 빌드 워크플로를 저장소(main)에 넣는다.
/// 이미 있는 파일은 overwrite 가 아니면 건너뛴다.
pub fn commit_script(repo: &str, dockerfile: &str, overwrite: bool) -> Option<String> {
    let repo = github::valid_repo(repo)?;
    if dockerfile.trim().is_empty() || dockerfile.len() > 20_000 {
        return None;
    }
    let files: [(&str, &str); 3] = [
        ("Dockerfile", dockerfile),
        (".dockerignore", DOCKERIGNORE),
        (WORKFLOW_PATH, WORKFLOW),
    ];
    let mut script = String::from("set -e\nPS4='$ '\n");
    for (path, content) in files {
        let b64 = base64(content.as_bytes());
        script.push_str(&format!(
            "SHA=$(gh api repos/{repo}/contents/{path} --jq .sha 2>/dev/null || true)\nif [ -n \"$SHA\" ] && [ \"{ow}\" != 1 ]; then\n  echo '→ {path} 은(는) 이미 있어 건너뜁니다(덮어쓰기를 켜면 바꿉니다).'\nelse\n  set -x\n  gh api -X PUT repos/{repo}/contents/{path} -f message='{path} 추가 (클라우드 인프라 구축 센터)' -f content='{b64}' ${{SHA:+-f sha=\"$SHA\"}} --silent\n  {{ set +x; }} 2>/dev/null\n  echo '→ {path} 을(를) 저장소에 넣었습니다.'\nfi\n",
            ow = u8::from(overwrite),
        ));
    }
    script.push_str("echo '→ 저장소에 push 되어 GitHub Actions 가 이미지를 빌드합니다. GitHub CI/CD 탭에서 진행을 볼 수 있습니다.'\n");
    Some(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn project_kind_comes_from_root_files() {
        assert_eq!(
            detect(&names(&["package.json", "index.js"])),
            Some(Kind::Node)
        );
        assert_eq!(detect(&names(&["Cargo.toml", "src"])), Some(Kind::Rust));
        assert_eq!(detect(&names(&["go.mod"])), Some(Kind::Go));
        assert_eq!(detect(&names(&["requirements.txt"])), Some(Kind::Python));
        assert_eq!(
            detect(&names(&["index.html", "Dockerfile"])),
            Some(Kind::Static)
        );
        assert_eq!(detect(&names(&["README.md"])), None);
    }

    #[test]
    fn scan_output_is_split_into_parts() {
        let out = "package.json\nsrc\n@@PKG\n{\"scripts\":{\"start\":\"x\"}}\n\n@@CARGO\n";
        let (files, pkg, cargo) = parse_scan(out);
        assert_eq!(files, vec!["package.json", "src"]);
        assert!(pkg.contains("\"start\""));
        assert!(cargo.trim().is_empty());
        let (files, _, _) = parse_scan("gh: Not Found (HTTP 404)\n@@PKG\n@@CARGO\n");
        assert!(files.is_empty());
    }

    #[test]
    fn drafts_follow_the_project() {
        let (node, port) = suggest(
            Kind::Node,
            &names(&["package.json", "package-lock.json"]),
            "{\"scripts\":{\"start\":\"node a.js\"}}",
            "",
        );
        assert!(node.contains("npm ci --omit=dev") && node.contains("[\"npm\", \"start\"]"));
        assert_eq!(port, 3000);
        let (rust, port) = suggest(
            Kind::Rust,
            &names(&["Cargo.toml"]),
            "",
            "[package]\nname = \"my-app\"\n[dependencies]\nname = \"x\"\n",
        );
        assert!(rust.contains("target/release/my-app") && rust.contains("AS build"));
        assert_eq!(port, 8080);
        let (stat, port) = suggest(Kind::Static, &names(&["index.html"]), "", "");
        assert!(stat.starts_with("FROM nginx:alpine"));
        assert_eq!(port, 80);
        assert!(
            suggest(Kind::Python, &names(&["main.py"]), "", "")
                .0
                .contains("main.py")
        );
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64("한".as_bytes()), "7ZWc");
    }

    #[test]
    fn commit_script_is_valid_bash_and_skips_existing() {
        let script = commit_script("o/r", "FROM nginx:alpine\n", false).unwrap();
        assert!(script.contains("repos/o/r/contents/Dockerfile"));
        assert!(script.contains(".github/workflows/build.yml"));
        assert!(script.contains("[ \"0\" != 1 ]"));
        let overwrite = commit_script("o/r", "FROM x\n", true).unwrap();
        assert!(overwrite.contains("[ \"1\" != 1 ]"));
        assert!(commit_script("o/r", "   ", false).is_none());
        assert!(commit_script("bad;id/r", "FROM x\n", false).is_none());
        let status = std::process::Command::new("bash")
            .args(["-n", "-c", &script])
            .status()
            .expect("bash");
        assert!(status.success(), "문법 오류: {script}");
    }
}
