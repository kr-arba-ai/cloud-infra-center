//! Docker 작업 스크립트. 대상은 Floating IP로 접속하는 Ubuntu VM이다.
//! 사용자 입력(이름·이미지·포트)은 여기서 한 번 더 형식을 검사한 뒤에만 스크립트에 들어간다.

/// 같은 VM에서 apt 잠금(cloud-init 첫 부팅 작업)이 풀릴 때까지 기다리는 공통 머리말.
/// apt/dpkg 가 다른 곳에서 돌고 있으면(예: 이전에 취소한 작업이 VM 안에서 아직 도는 중, 첫 부팅 자동 업데이트) 끝날 때까지 기다린다.
pub const HEADER: &str = "set -e\nexport DEBIAN_FRONTEND=noninteractive\ncloud-init status --wait >/dev/null 2>&1 || true\napt_idle() { { set +x; } 2>/dev/null; for i in $(seq 1 300); do pgrep -x apt-get >/dev/null || pgrep -x apt >/dev/null || pgrep -x dpkg >/dev/null || break; [ $i -eq 1 ] && echo '→ 다른 apt 작업이 끝나길 기다립니다…'; sleep 3; done; set -x; }\nPS4='$ '\nset -x\n";

/// 컨테이너 이름: 소문자·숫자·하이픈·밑줄, 1~40자, 영숫자로 시작.
pub fn container_name(input: &str) -> Option<String> {
    let name = input.trim();
    let ok = !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
    ok.then(|| name.to_string())
}

/// 이미지 이름: `레지스트리/경로:태그` 에 쓰이는 문자만 허용한다.
pub fn image_ref(input: &str) -> Option<String> {
    let image = input.trim();
    let ok = !image.is_empty()
        && image.len() <= 100
        && !image.starts_with(['-', '.', '/'])
        && image.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_' | '/' | ':')
        });
    ok.then(|| image.to_string())
}

/// 호스트 포트: 1024~65535
pub fn host_port(input: &str) -> Option<u16> {
    input
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port >= 1024)
}

pub fn install_script() -> String {
    format!(
        "{HEADER}apt_idle
sudo apt-get -o DPkg::Lock::Timeout=180 update -qq
sudo apt-get -o DPkg::Lock::Timeout=180 install -y -qq ca-certificates curl
sudo install -m 0755 -d /etc/apt/keyrings
sudo curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o /etc/apt/keyrings/docker.asc
sudo chmod a+r /etc/apt/keyrings/docker.asc
{{ set +x; }} 2>/dev/null
echo '$ echo \"deb [signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/ubuntu <코드명> stable\" | sudo tee /etc/apt/sources.list.d/docker.list'
echo \"deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/ubuntu $(. /etc/os-release && echo \"${{UBUNTU_CODENAME:-$VERSION_CODENAME}}\") stable\" | sudo tee /etc/apt/sources.list.d/docker.list >/dev/null
set -x
apt_idle
sudo apt-get -o DPkg::Lock::Timeout=180 update -qq
sudo apt-get -o DPkg::Lock::Timeout=180 install -y -qq -o Dpkg::Options::=--force-confold docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
sudo usermod -aG docker \"$USER\"
sudo docker run --rm hello-world
"
    )
}

/// Docker 삭제. 쿠버네티스 노드는 같은 containerd 를 쓰므로 containerd.io 는 남기고 Docker 만 지운다.
/// remove_data 이면 컨테이너와 이미지(/var/lib/docker)까지 지운다.
pub fn uninstall_script(remove_data: bool) -> String {
    let data = if remove_data {
        "sudo docker ps -aq | xargs -r sudo docker rm -f\n"
    } else {
        ""
    };
    let wipe = if remove_data {
        "sudo rm -rf /var/lib/docker\n"
    } else {
        ""
    };
    format!(
        "{HEADER}apt_idle
{data}sudo systemctl stop docker.service docker.socket
PKGS='docker-ce docker-ce-cli docker-buildx-plugin docker-compose-plugin docker-ce-rootless-extras'
{{ set +x; }} 2>/dev/null
if [ -f /etc/kubernetes/kubelet.conf ]; then
  echo '→ 쿠버네티스 노드라서 containerd.io 는 남기고 Docker 만 지웁니다.'
else
  PKGS=\"$PKGS containerd.io\"
fi
set -x
sudo apt-get -o DPkg::Lock::Timeout=180 purge -y -qq $PKGS
sudo rm -f /etc/apt/sources.list.d/docker.list /etc/apt/keyrings/docker.asc
{wipe}{{ set +x; }} 2>/dev/null
command -v docker >/dev/null 2>&1 && echo '⚠ docker 명령이 아직 남아 있습니다.' || echo '→ Docker 를 삭제했습니다.'
"
    )
}

/// 컨테이너 실행: 호스트 포트 → 컨테이너 포트 80(기본) 연결.
pub fn run_script(name: &str, image: &str, host_port: u16, container_port: u16) -> String {
    format!(
        "{HEADER}sudo docker run -d --name {name} -p {host_port}:{container_port} {image}\nsudo docker ps --filter name={name}\n"
    )
}

/// 컨테이너 동작: start / stop / rm
pub fn action_script(action: &str, name: &str) -> Option<String> {
    let name = container_name(name)?;
    let command = match action {
        "start" => format!("sudo docker start {name}"),
        "stop" => format!("sudo docker stop {name}"),
        "rm" => format!("sudo docker rm -f {name}"),
        _ => return None,
    };
    Some(format!("{HEADER}{command}\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn uninstall_keeps_containerd_on_kubernetes_nodes() {
        let script = super::uninstall_script(false);
        assert!(script.contains("/etc/kubernetes/kubelet.conf"));
        assert!(script.contains("purge -y -qq $PKGS"));
        assert!(
            !script.contains("/var/lib/docker"),
            "데이터는 옵션일 때만 지운다"
        );
        let wipe = super::uninstall_script(true);
        assert!(wipe.contains("rm -rf /var/lib/docker") && wipe.contains("docker rm -f"));
        let status = std::process::Command::new("bash")
            .args(["-n", "-c", &wipe])
            .status()
            .expect("bash");
        assert!(status.success());
    }

    #[test]
    fn install_keeps_existing_containerd_config() {
        // 쿠버네티스 노드는 /etc/containerd/config.toml 이 이미 있다. 물어보는 단계에서 멈추지 않고 기존 설정을 유지해야 한다.
        assert!(super::install_script().contains("--force-confold"));
    }

    use super::*;

    #[test]
    fn rejects_unsafe_names_images_and_ports() {
        assert!(container_name("web-1").is_some());
        assert!(container_name("web;id").is_none());
        assert!(container_name("-x").is_none());
        assert!(container_name("Web").is_none());
        assert!(image_ref("nginx:alpine").is_some());
        assert!(image_ref("ghcr.io/user/app:1.0").is_some());
        assert!(image_ref("nginx; rm -rf /").is_none());
        assert!(image_ref("$(id)").is_none());
        assert!(image_ref("--privileged").is_none());
        assert_eq!(host_port("8080"), Some(8080));
        assert_eq!(host_port("80"), None);
        assert_eq!(host_port("99999"), None);
        assert_eq!(host_port("abc"), None);
    }

    #[test]
    fn action_scripts_only_for_known_actions() {
        assert!(action_script("rm", "web").is_some());
        assert!(action_script("exec", "web").is_none());
        assert!(action_script("rm", "w;x").is_none());
    }
}
