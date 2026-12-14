//! kube-vip 로 컨트롤 플레인 앞에 가상 IP(VIP)를 두는 스크립트.
//! 순서: VIP 예약(OpenStack) → CP 마다 API 인증서에 VIP 추가 → CP 마다 kube-vip 설치
//! → 모든 노드의 접속 주소를 VIP 로 교체 → kube-proxy · cluster-info 갱신.
//! 중간에 실패해도 처음부터 다시 실행할 수 있게, 각 단계는 여러 번 실행해도 같은 결과가 되도록 만든다.

use super::kubernetes::{HEADER, KUBECTL};

/// VIP 를 예약해 두는 Neutron 포트 이름.
pub const VIP_PORT: &str = "cic-k8s-vip";

/// 쓸 수 있는 VIP 인가: 마스터와 같은 /24 안의 주소이고, 게이트웨이·브로드캐스트·기존 VM 주소가 아니다.
pub fn valid_vip(vip: &str, master_ip: &str, used: &[&str]) -> bool {
    let (Ok(v), Ok(m)) = (
        vip.parse::<std::net::Ipv4Addr>(),
        master_ip.parse::<std::net::Ipv4Addr>(),
    ) else {
        return false;
    };
    let (v, m) = (v.octets(), m.octets());
    v[..3] == m[..3] && (2..=254).contains(&v[3]) && !used.contains(&vip)
}

/// 화면에 처음 채워 둘 VIP: 마스터 대역의 .10 부터 비어 있는 첫 주소.
pub fn suggest_vip(master_ip: &str, used: &[&str]) -> String {
    let Some((prefix, _)) = master_ip.rsplit_once('.') else {
        return String::new();
    };
    (10..=254)
        .map(|n| format!("{prefix}.{n}"))
        .find(|ip| !used.contains(&ip.as_str()))
        .unwrap_or_default()
}

/// 스크립트는 `bash -se` 의 표준 입력으로 흘려 보내므로, 입력을 읽는 명령(예: `ctr run`)이 있으면 남은 줄을 삼키고
/// 성공으로 끝나 버린다. 본문을 `{ }` 로 묶어 bash 가 끝까지 읽은 뒤에 실행하게 한다.
fn fill(body: &str, vip: &str) -> String {
    format!(
        "{HEADER}set -o pipefail\n{{\n{}}} </dev/null\n",
        body.replace("@KUBECTL@", KUBECTL).replace("@VIP@", vip)
    )
}

/// 컨트롤 플레인마다 한 대씩: 백업 → 클러스터 설정에 VIP 추가 → API 서버 인증서 재발급 → API 서버 재시작.
pub fn cert_script(vip: &str, external: Option<&str>) -> String {
    fill(
        r#"TS=$(date +%Y%m%d-%H%M%S)
sudo cp -a /etc/kubernetes /root/kubernetes.bak-$TS
@KUBECTL@ -n kube-system get cm kubeadm-config -o jsonpath='{.data.ClusterConfiguration}' > /tmp/cic-kubeadm.yaml
python3 - <<'PY'
import yaml
path = '/tmp/cic-kubeadm.yaml'
conf = yaml.safe_load(open(path))
old = str(conf.get('controlPlaneEndpoint') or '').split(':')[0]
api = conf.get('apiServer') or {}
sans = api.get('certSANs') or []
for name in ('@VIP@', '@FIP@', old):
    if name and name not in sans:
        sans.append(name)
api['certSANs'] = sans
conf['apiServer'] = api
conf['controlPlaneEndpoint'] = '@VIP@:6443'
yaml.safe_dump(conf, open(path, 'w'), default_flow_style=False, sort_keys=False)
PY
sudo mkdir -p /root/apiserver-$TS
sudo mv /etc/kubernetes/pki/apiserver.crt /etc/kubernetes/pki/apiserver.key /root/apiserver-$TS/
if ! sudo kubeadm init phase certs apiserver --config /tmp/cic-kubeadm.yaml; then
  sudo cp /root/apiserver-$TS/apiserver.crt /root/apiserver-$TS/apiserver.key /etc/kubernetes/pki/
  echo '인증서를 만들지 못해 원래 것으로 되돌렸습니다'; exit 1
fi
sudo kubeadm init phase upload-config kubeadm --config /tmp/cic-kubeadm.yaml
sudo pkill -x kube-apiserver || true
sleep 10
{ set +x; } 2>/dev/null
echo '→ API 서버가 새 인증서로 다시 뜨길 기다립니다…'
ok=0
for i in $(seq 1 60); do
  sleep 3
  if curl -ksf --max-time 3 https://127.0.0.1:6443/readyz >/dev/null && echo | openssl s_client -connect 127.0.0.1:6443 2>/dev/null | openssl x509 -noout -ext subjectAltName 2>/dev/null | grep -qw '@VIP@'; then ok=1; break; fi
done
[ $ok = 1 ] || { echo 'API 서버가 3분 안에 올라오지 않았습니다. 백업: /root/kubernetes.bak-'$TS; exit 1; }
echo '→ 인증서에 VIP 가 들어갔습니다'
"#,
        vip,
    )
    .replace("@FIP@", external.unwrap_or(""))
}

/// 앞 단계 출력의 `VIPFIP 주소` 줄에서 VIP 에 붙인 Floating IP 를 꺼낸다.
pub fn extract_floating(previous_output: &str) -> Option<String> {
    previous_output
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("VIPFIP "))
        .and_then(|ip| ip.trim().parse::<std::net::Ipv4Addr>().ok())
        .map(|ip| ip.to_string())
}

/// 컨트롤 플레인마다: kube-vip static pod 를 설치하고 VIP 가 응답할 때까지 기다린다.
pub fn install_script(vip: &str, load_balance: bool) -> String {
    let lb = if load_balance { "1" } else { "0" };
    fill(
        r#"IFACE=$(ip -4 route show default | awk '{print $5; exit}')
VER=$(curl -fsSL https://api.github.com/repos/kube-vip/kube-vip/releases/latest | python3 -c 'import json,sys; print(json.load(sys.stdin)["tag_name"])')
IMG=ghcr.io/kube-vip/kube-vip:$VER
sudo modprobe ip_vs
sudo modprobe ip_vs_rr
printf 'ip_vs\nip_vs_rr\n' | sudo tee /etc/modules-load.d/kube-vip.conf >/dev/null
sudo ctr image pull $IMG >/dev/null
# kube-vip 전용 kubeconfig: 자기 노드의 API 서버를 본다. VIP 를 보게 두면 VIP 가 끊겼을 때 넘겨받지 못한다.
# (admin.conf 의 복사본이라, 인증서를 갱신(kubeadm certs renew)한 뒤에는 VIP 를 다시 적용해야 한다)
sudo sed -E 's#(server: https://)[^[:space:]]+:6443#\1kubernetes:6443#' /etc/kubernetes/admin.conf | sudo tee /etc/kubernetes/kube-vip.conf >/dev/null
sudo chmod 600 /etc/kubernetes/kube-vip.conf
sudo ctr run --rm --net-host $IMG cic-kube-vip-$$ /kube-vip manifest pod --interface $IFACE --address @VIP@ --controlplane --arp --leaderElection </dev/null > /tmp/kube-vip.yaml
LB=@LB@ python3 - <<'PY'
import os, yaml
path = '/tmp/kube-vip.yaml'
pod = yaml.safe_load(open(path))
env = [e for e in pod['spec']['containers'][0].get('env', []) if e['name'] not in ('lb_enable', 'lb_port')]
if os.environ['LB'] == '1':
    env += [{'name': 'lb_enable', 'value': 'true'}, {'name': 'lb_port', 'value': '6443'}]
pod['spec']['containers'][0]['env'] = env
for volume in pod['spec'].get('volumes', []):
    if volume.get('hostPath', {}).get('path') == '/etc/kubernetes/admin.conf':
        volume['hostPath']['path'] = '/etc/kubernetes/kube-vip.conf'
pod['spec']['hostAliases'] = [{'ip': '127.0.0.1', 'hostnames': ['kubernetes']}]
yaml.safe_dump(pod, open(path, 'w'), default_flow_style=False, sort_keys=False)
PY
sudo install -m 600 /tmp/kube-vip.yaml /etc/kubernetes/manifests/kube-vip.yaml
{ set +x; } 2>/dev/null
echo '→ VIP @VIP@ 가 응답하길 기다립니다…'
ok=0
for i in $(seq 1 60); do
  curl -ksf --max-time 3 https://@VIP@:6443/readyz >/dev/null && { ok=1; break; }
  sleep 3
done
[ $ok = 1 ] || { echo 'VIP 가 3분 안에 응답하지 않았습니다. 접속 주소는 아직 바꾸지 않았습니다.'; exit 1; }
echo '→ VIP 응답 확인'
"#,
        vip,
    )
    .replace("@LB@", lb)
}

/// 노드마다: VIP 가 닿는 것을 확인한 뒤 접속 주소를 VIP 로 바꾼다.
pub fn switch_script(vip: &str, control_plane: bool) -> String {
    let files = if control_plane {
        "/etc/kubernetes/kubelet.conf /etc/kubernetes/admin.conf"
    } else {
        "/etc/kubernetes/kubelet.conf"
    };
    fill(
        r#"curl -ksf --max-time 5 https://@VIP@:6443/readyz >/dev/null || { echo 'VIP 에 접속할 수 없어 이 노드의 주소를 바꾸지 않습니다'; exit 1; }
for f in @FILES@; do sudo sed -i -E 's#(server: https://)[0-9.]+:6443#\1@VIP@:6443#' $f; done
if [ -f "$HOME/.kube/config" ]; then sed -i -E 's#(server: https://)[0-9.]+:6443#\1@VIP@:6443#' "$HOME/.kube/config"; fi
sudo systemctl restart kubelet
"#,
        vip,
    )
    .replace("@FILES@", files)
}

/// 마지막에 마스터에서 한 번: kube-proxy 와 새 노드 join 에 쓰는 cluster-info 의 주소를 바꾼다.
pub fn finish_script(vip: &str) -> String {
    fill(
        r#"for item in kube-system/kube-proxy kube-public/cluster-info; do
  @KUBECTL@ -n ${item%/*} get cm ${item#*/} -o yaml | sed -E 's#(server: https://)[0-9.]+:6443#\1@VIP@:6443#' | @KUBECTL@ replace -f -
done
@KUBECTL@ -n kube-system rollout restart daemonset kube-proxy
@KUBECTL@ get nodes -o wide
{ set +x; } 2>/dev/null
echo '→ VIP 구성 완료: @VIP@:6443'
"#,
        vip,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn vip_must_be_a_free_address_in_the_master_subnet() {
        let used = ["10.10.0.206", "10.10.0.10"];
        assert!(valid_vip("10.10.0.11", "10.10.0.206", &used));
        for bad in [
            "10.10.0.10",
            "10.10.0.1",
            "10.10.0.255",
            "10.10.1.11",
            "10.10.0.11; id",
            "",
        ] {
            assert!(!valid_vip(bad, "10.10.0.206", &used), "{bad}");
        }
        assert_eq!(suggest_vip("10.10.0.206", &used), "10.10.0.11");
    }

    #[test]
    fn scripts_are_filled_in_and_valid_bash() {
        let vip = "10.10.0.10";
        for script in [
            cert_script(vip, Some("192.168.1.240")),
            install_script(vip, true),
            switch_script(vip, true),
            switch_script(vip, false),
            finish_script(vip),
        ] {
            assert!(script.contains(vip));
            assert!(
                script.ends_with("} </dev/null\n"),
                "표준 입력을 읽는 명령이 남은 줄을 삼키면 안 된다"
            );
            for hole in ["@VIP@", "@KUBECTL@", "@LB@", "@FILES@", "@FIP@"] {
                assert!(!script.contains(hole), "{hole} 가 남아 있다");
            }
            if let Some(ok) = bash_accepts(&script) {
                assert!(ok, "bash 문법 오류:\n{script}");
            }
        }
        assert!(!switch_script(vip, false).contains("admin.conf"));
        assert_eq!(
            extract_floating("noise\nVIPFIP 192.168.1.240\n").as_deref(),
            Some("192.168.1.240")
        );
        assert!(extract_floating("VIPFIP 1.2.3.4'; id").is_none());
        for verify in [false, true] {
            let script = crate::infra::openstack::vip_floating_script("arba", vip, verify).unwrap();
            if let Some(ok) = bash_accepts(&script) {
                assert!(ok, "bash 문법 오류:\n{script}");
            }
        }
        assert!(install_script(vip, true).contains("LB=1"));
        assert!(install_script(vip, false).contains("LB=0"));
        assert!(install_script(vip, false).contains("/etc/kubernetes/kube-vip.conf"));
    }
}
