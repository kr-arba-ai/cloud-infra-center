//! kubeadm 클러스터 구축과 앱 배포 스크립트. 공식 kubeadm 절차(사전 설정 → 런타임 → 도구 → init → CNI → join)를 따른다.

/// apt/dpkg 가 다른 곳에서 돌고 있으면(예: 이전에 취소한 작업이 VM 안에서 아직 도는 중, 첫 부팅 자동 업데이트) 끝날 때까지 기다린다.
pub const HEADER: &str = "set -e\nexport DEBIAN_FRONTEND=noninteractive\ncloud-init status --wait >/dev/null 2>&1 || true\napt_idle() { { set +x; } 2>/dev/null; for i in $(seq 1 300); do pgrep -x apt-get >/dev/null || pgrep -x apt >/dev/null || pgrep -x dpkg >/dev/null || break; [ $i -eq 1 ] && echo '→ 다른 apt 작업이 끝나길 기다립니다…'; sleep 3; done; set -x; }\nPS4='$ '\nset -x\n";
pub const KUBECTL: &str = "sudo kubectl --kubeconfig /etc/kubernetes/admin.conf";

/// 모든 노드 공통: swap 끄기, 커널 모듈·sysctl, containerd, kubeadm/kubelet/kubectl.
pub fn prepare_node_script() -> String {
    format!(
        "{HEADER}sudo swapoff -a
sudo sed -i '/ swap / s/^/#/' /etc/fstab
printf 'overlay\\nbr_netfilter\\n' | sudo tee /etc/modules-load.d/k8s.conf >/dev/null
sudo modprobe overlay
sudo modprobe br_netfilter
printf 'net.bridge.bridge-nf-call-iptables=1\\nnet.bridge.bridge-nf-call-ip6tables=1\\nnet.ipv4.ip_forward=1\\n' | sudo tee /etc/sysctl.d/k8s.conf >/dev/null
sudo sysctl --system >/dev/null
apt_idle
sudo apt-get -o DPkg::Lock::Timeout=180 update -qq
sudo apt-get -o DPkg::Lock::Timeout=180 install -y -qq containerd apt-transport-https ca-certificates curl gpg
sudo mkdir -p /etc/containerd
containerd config default | sudo tee /etc/containerd/config.toml >/dev/null
sudo sed -i 's/SystemdCgroup = false/SystemdCgroup = true/' /etc/containerd/config.toml
sudo systemctl restart containerd
{{ set +x; }} 2>/dev/null
MINOR=$(curl -fsSL https://dl.k8s.io/release/stable.txt | cut -d. -f1,2)
echo \"→ 설치할 Kubernetes 버전 계열: $MINOR (공식 stable)\"
set -x
sudo mkdir -p -m 755 /etc/apt/keyrings
curl -fsSL \"https://pkgs.k8s.io/core:/stable:/$MINOR/deb/Release.key\" | sudo gpg --dearmor --yes -o /etc/apt/keyrings/kubernetes-apt-keyring.gpg
{{ set +x; }} 2>/dev/null
echo \"deb [signed-by=/etc/apt/keyrings/kubernetes-apt-keyring.gpg] https://pkgs.k8s.io/core:/stable:/$MINOR/deb/ /\" | sudo tee /etc/apt/sources.list.d/kubernetes.list >/dev/null
set -x
apt_idle
sudo apt-get -o DPkg::Lock::Timeout=180 update -qq
sudo apt-get -o DPkg::Lock::Timeout=180 install -y -qq kubelet kubeadm kubectl
sudo apt-mark hold kubelet kubeadm kubectl
sudo systemctl enable --now kubelet
"
    )
}

/// 마스터: 컨트롤 플레인 초기화 + kubeconfig + Flannel(CNI).
pub fn init_master_script(advertise_ip: &str) -> Option<String> {
    is_ipv4(advertise_ip).then(|| {
        format!(
            "{HEADER}sudo kubeadm init --pod-network-cidr=10.244.0.0/16 --apiserver-advertise-address={advertise_ip} --control-plane-endpoint={advertise_ip}:6443
mkdir -p \"$HOME/.kube\"
sudo cp -f /etc/kubernetes/admin.conf \"$HOME/.kube/config\"
sudo chown \"$(id -u):$(id -g)\" \"$HOME/.kube/config\"
kubectl apply -f https://github.com/flannel-io/flannel/releases/latest/download/kube-flannel.yml
"
        )
    })
}

/// 이미 만든 클러스터(단일 마스터)에 컨트롤 플레인을 더할 수 있게, 클러스터 설정에 공용 접속 주소(controlPlaneEndpoint)를 넣는다.
/// 이미 들어 있으면 그대로 둔다. 마스터의 API 서버 인증서에는 이 주소가 이미 들어 있어 워커·kubectl 은 그대로 동작한다.
pub fn set_control_plane_endpoint_script(master_ip: &str) -> Option<String> {
    is_ipv4(master_ip).then(|| {
        let body = r#"CC=$(@KUBECTL@ -n kube-system get cm kubeadm-config -o jsonpath='{.data.ClusterConfiguration}')
{ set +x; } 2>/dev/null
if echo "$CC" | grep -q '^controlPlaneEndpoint:'; then
  echo '→ controlPlaneEndpoint 가 이미 설정되어 있습니다'
else
  echo '$ kubectl -n kube-system patch cm kubeadm-config  # controlPlaneEndpoint: @IP@:6443 추가'
  PATCH=$(printf '%s\ncontrolPlaneEndpoint: @IP@:6443\n' "$CC" | python3 -c 'import json,sys; print(json.dumps({"data":{"ClusterConfiguration":sys.stdin.read()}}))')
  @KUBECTL@ -n kube-system patch cm kubeadm-config --type merge -p "$PATCH"
fi
set -x
"#;
        format!("{HEADER}{}", body.replace("@KUBECTL@", KUBECTL).replace("@IP@", master_ip))
    })
}

/// 마스터에서 join 명령을 만든다. 출력의 마지막 줄이 명령이다.
pub fn print_join_command_script() -> String {
    "sudo kubeadm token create --print-join-command\n".to_string()
}

/// 컨트롤 플레인 추가용: join 명령과 인증서 키(두 시간 유효)를 함께 출력한다.
pub fn print_control_plane_join_script() -> String {
    "sudo kubeadm token create --print-join-command
echo \"CERTKEY $(sudo kubeadm init phase upload-certs --upload-certs 2>/dev/null | tail -1)\"
"
    .to_string()
}

/// 앞 단계 출력에서 컨트롤 플레인 join 명령(--control-plane --certificate-key)을 만든다.
pub fn extract_control_plane_join_command(previous_output: &str) -> Option<String> {
    let join = extract_join_command(previous_output)?;
    let key = previous_output
        .lines()
        .rev()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("CERTKEY "))?
        .trim();
    (key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("{join} --control-plane --certificate-key {key}"))
}

/// 앞 단계 출력에서 join 명령을 꺼낸다. 형식이 정확히 맞을 때만 돌려준다.
pub fn extract_join_command(previous_output: &str) -> Option<String> {
    let line = previous_output
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with("kubeadm join "))?;
    let parts: Vec<&str> = line.split_whitespace().collect();
    let valid = parts.len() == 7
        && parts[2]
            .rsplit_once(':')
            .is_some_and(|(ip, port)| is_ipv4(ip) && port == "6443")
        && parts[3] == "--token"
        && parts[4]
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.')
        && parts[5] == "--discovery-token-ca-cert-hash"
        && parts[6]
            .strip_prefix("sha256:")
            .is_some_and(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()));
    valid.then(|| line.to_string())
}

pub fn join_script(join_command: &str) -> String {
    format!("{HEADER}sudo {join_command}\n")
}

/// 앱 배포: Deployment + NodePort Service. 마지막에 접속 포트를 출력한다.
pub fn deploy_script(name: &str, image: &str, replicas: u32, container_port: u16) -> String {
    format!(
        "{HEADER}{KUBECTL} create deployment {name} --image={image} --replicas={replicas} --port={container_port}
{KUBECTL} expose deployment {name} --port={container_port} --type=NodePort
{{ set +x; }} 2>/dev/null
echo \"→ NodePort: $({KUBECTL} get svc {name} -o jsonpath='{{.spec.ports[0].nodePort}}')\"
"
    )
}

pub fn scale_script(name: &str, replicas: u32) -> String {
    format!("{HEADER}{KUBECTL} scale deployment {name} --replicas={replicas}\n")
}

pub fn delete_pod_script(pod: &str) -> String {
    format!("{HEADER}{KUBECTL} delete pod {pod}\n")
}

pub fn delete_app_script(name: &str) -> String {
    format!("{HEADER}{KUBECTL} delete service,deployment {name}\n")
}

fn is_ipv4(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 3
                && p.chars().all(|c| c.is_ascii_digit())
                && p.parse::<u8>().is_ok()
        })
}

/// Kubernetes 리소스 이름(DNS-1123): 소문자·숫자·하이픈, 1~40자.
pub fn resource_name(input: &str) -> Option<String> {
    let name = input.trim();
    let ok = !name.is_empty()
        && name.len() <= 40
        && name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    ok.then(|| name.to_string())
}

pub fn replicas(input: &str) -> Option<u32> {
    input
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=10).contains(n))
}

#[cfg(test)]
mod tests {
    /// 만든 스크립트가 bash 문법 검사를 통과하는지(bash 가 없는 환경에서는 건너뜀).
    fn bash_accepts(script: &str) -> Option<bool> {
        use std::io::Write;
        let mut child = std::process::Command::new("bash")
            .args(["-n"])
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        child.stdin.take()?.write_all(script.as_bytes()).ok()?;
        Some(child.wait().ok()?.success())
    }

    #[test]
    fn install_scripts_wait_for_apt_and_are_valid_bash() {
        for script in [
            super::prepare_node_script(),
            crate::infra::docker::install_script(),
        ] {
            assert!(
                script.contains("apt_idle\nsudo apt-get"),
                "apt 잠금 대기가 있어야 한다"
            );
            if let Some(ok) = bash_accepts(&script) {
                assert!(ok, "bash 문법 오류:\n{script}");
            }
        }
    }

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn extracts_only_well_formed_join_commands() {
        let good = format!(
            "noise\nkubeadm join 10.10.0.5:6443 --token abcdef.0123456789abcdef --discovery-token-ca-cert-hash sha256:{HASH}\n"
        );
        assert!(extract_join_command(&good).is_some());
        let injected = format!(
            "kubeadm join 10.10.0.5:6443 --token a.b --discovery-token-ca-cert-hash sha256:{HASH}; rm -rf /"
        );
        assert!(extract_join_command(&injected).is_none());
        let wrong_port = format!(
            "kubeadm join 10.10.0.5:22 --token a.b --discovery-token-ca-cert-hash sha256:{HASH}"
        );
        assert!(extract_join_command(&wrong_port).is_none());
        assert!(extract_join_command("nothing here").is_none());
    }

    #[test]
    fn builds_control_plane_join_only_with_a_valid_key() {
        let key = "ab".repeat(32);
        let out = format!(
            "kubeadm join 10.10.0.5:6443 --token abcdef.0123456789abcdef --discovery-token-ca-cert-hash sha256:{HASH}\nCERTKEY {key}\n"
        );
        let cmd = extract_control_plane_join_command(&out).unwrap();
        assert!(cmd.ends_with(&format!("--control-plane --certificate-key {key}")));
        let bad = out.replace(&key, "zz; id");
        assert!(extract_control_plane_join_command(&bad).is_none());
        assert!(
            init_master_script("10.10.0.5")
                .unwrap()
                .contains("--control-plane-endpoint=10.10.0.5:6443")
        );
    }

    #[test]
    fn endpoint_script_is_valid_bash_and_rejects_bad_ip() {
        let script = set_control_plane_endpoint_script("10.10.0.206").unwrap();
        assert!(script.contains("controlPlaneEndpoint: 10.10.0.206:6443"));
        assert!(!script.contains("@IP@") && !script.contains("@KUBECTL@"));
        assert!(set_control_plane_endpoint_script("10.10.0.206; id").is_none());
        if let Some(ok) = bash_accepts(&script) {
            assert!(ok, "bash 문법 오류:\n{script}");
        }
    }

    #[test]
    fn validates_names_and_numbers() {
        assert!(resource_name("web").is_some());
        assert!(resource_name("Web").is_none());
        assert!(resource_name("web;id").is_none());
        assert!(resource_name("1web").is_none());
        assert_eq!(replicas("3"), Some(3));
        assert_eq!(replicas("0"), None);
        assert_eq!(replicas("99"), None);
        assert!(init_master_script("10.10.0.5").is_some());
        assert!(init_master_script("10.10.0.5; id").is_none());
    }
}
