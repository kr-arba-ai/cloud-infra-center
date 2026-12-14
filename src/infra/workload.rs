//! VM 안에서 실제로 돌고 있는 것을 조사한다: Docker 컨테이너, Kubernetes 노드와 Pod.
//! 서버가 재시작돼도 상태가 유지되도록 따로 저장하지 않고, 매번 VM에 접속해서 읽는다.

use super::haproxy::{self, LbInfo};

/// 컨테이너 한 개 (`docker ps -a` 한 줄).
#[derive(Clone, Default, Debug)]
pub struct ContainerInfo {
    pub name: String,
    pub image: String,
    pub status: String,
    /// 호스트에 열린 포트 (없으면 None)
    pub host_port: Option<u16>,
    pub running: bool,
}

#[derive(Clone, Default, Debug)]
pub struct K8sNode {
    pub name: String,
    pub status: String,
    pub version: String,
}

#[derive(Clone, Default, Debug)]
pub struct PodInfo {
    pub namespace: String,
    pub name: String,
    pub phase: String,
    pub node: String,
    /// 첫 번째 컨테이너의 이미지
    pub image: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K8sRole {
    Master,
    Worker,
}

/// VM 하나의 조사 결과.
#[derive(Clone, Default, Debug)]
pub struct Workload {
    /// SSH로 접속해 조사에 성공했는가 (부팅 중이면 false)
    pub reachable: bool,
    pub docker: bool,
    pub containers: Vec<ContainerInfo>,
    pub k8s: Option<K8sRole>,
    pub k8s_nodes: Vec<K8sNode>,
    pub pods: Vec<PodInfo>,
    /// kube-vip 가 설치된 컨트롤 플레인이면 그 VIP
    pub vip: Option<String>,
    /// 지금 이 VM 이 VIP 를 가지고 있는가
    pub vip_held: bool,
    /// kube-vip 의 부하 분산(IPVS)이 켜져 있는가
    pub vip_balanced: bool,
    /// HAProxy 가 설치된 VM 이면 그 상태
    pub lb: Option<LbInfo>,
}

/// VM 안에서 실행하는 조사 스크립트. 구역은 `@@이름` 줄로 나눈다.
pub const PROBE_SCRIPT: &str = r#"
echo "@@ok"
if command -v docker >/dev/null 2>&1; then
  echo "@@docker"
  sudo docker ps -a --format '{{.Names}}|{{.Image}}|{{.Status}}|{{.Ports}}' 2>/dev/null
fi
if [ -f /etc/kubernetes/admin.conf ]; then
  echo "@@master"
  K="sudo kubectl --kubeconfig /etc/kubernetes/admin.conf"
  echo "@@nodes"
  $K get nodes --no-headers 2>/dev/null
  echo "@@pods"
  $K get pods -A --no-headers -o custom-columns=NS:.metadata.namespace,NAME:.metadata.name,PHASE:.status.phase,NODE:.spec.nodeName,IMG:.spec.containers[0].image 2>/dev/null
  M=/etc/kubernetes/manifests/kube-vip.yaml
  if sudo test -f $M; then
    echo "@@vip"
    V=$(sudo grep -A1 -E 'name: (vip_)?address$' $M | sed -n 's/.*value: *[^0-9]*\([0-9.]*\).*/\1/p' | head -1)
    echo "addr $V"
    if [ -n "$V" ] && ip -4 -o addr show | grep -qF " $V/"; then echo held; fi
    if sudo grep -q 'name: lb_enable' $M; then echo balanced; fi
  fi
elif [ -f /etc/kubernetes/kubelet.conf ]; then
  echo "@@worker"
fi
"#;

/// `0.0.0.0:8080->80/tcp, [::]:8080->80/tcp` 에서 호스트 포트(8080)를 뽑는다.
fn host_port(ports: &str) -> Option<u16> {
    let after = ports.split("0.0.0.0:").nth(1)?;
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub fn parse_probe(text: &str) -> Workload {
    let mut workload = Workload::default();
    let mut section = "";
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("@@") {
            section = match name.trim() {
                "ok" => {
                    workload.reachable = true;
                    "ok"
                }
                "docker" => {
                    workload.docker = true;
                    "docker"
                }
                "master" => {
                    workload.k8s = Some(K8sRole::Master);
                    "master"
                }
                "worker" => {
                    workload.k8s = Some(K8sRole::Worker);
                    "worker"
                }
                "nodes" => "nodes",
                "pods" => "pods",
                "vip" => "vip",
                "haproxy" => {
                    workload.lb = Some(LbInfo::default());
                    "haproxy"
                }
                _ => "",
            };
            continue;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match section {
            "docker" => {
                let parts: Vec<&str> = line.splitn(4, '|').collect();
                if parts.len() == 4 {
                    workload.containers.push(ContainerInfo {
                        name: parts[0].to_string(),
                        image: parts[1].to_string(),
                        status: parts[2].to_string(),
                        host_port: host_port(parts[3]),
                        running: parts[2].starts_with("Up"),
                    });
                }
            }
            "nodes" => {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() >= 5 {
                    workload.k8s_nodes.push(K8sNode {
                        name: cols[0].into(),
                        status: cols[1].into(),
                        version: cols[4].into(),
                    });
                }
            }
            "pods" => {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() >= 3 {
                    workload.pods.push(PodInfo {
                        namespace: cols[0].into(),
                        name: cols[1].into(),
                        phase: cols[2].into(),
                        node: cols.get(3).unwrap_or(&"").to_string(),
                        image: cols.get(4).unwrap_or(&"").to_string(),
                    });
                }
            }
            "haproxy" => {
                if let Some(lb) = workload.lb.as_mut() {
                    haproxy::parse_line(lb, line);
                }
            }
            "vip" => match line.split_once(' ') {
                Some(("addr", ip)) => workload.vip = Some(ip.trim().to_string()),
                _ if line == "held" => workload.vip_held = true,
                _ if line == "balanced" => workload.vip_balanced = true,
                _ => {}
            },
            _ => {}
        }
    }
    workload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_docker_and_kubernetes_sections() {
        let text = "@@ok
@@docker
web|nginx:alpine|Up 3 minutes|0.0.0.0:8080->80/tcp, [::]:8080->80/tcp
old|hello-world|Exited (0) 2 hours ago|
@@master
@@nodes
m1 Ready control-plane 5m v1.35.0
w1 NotReady <none> 1m v1.35.0
@@pods
default web-abc Running w1
kube-system etcd-m1 Running m1
";
        let w = parse_probe(text);
        assert!(w.reachable && w.docker);
        assert_eq!(w.containers.len(), 2);
        assert_eq!(w.containers[0].host_port, Some(8080));
        assert!(w.containers[0].running && !w.containers[1].running);
        assert_eq!(w.k8s, Some(K8sRole::Master));
        assert_eq!(w.k8s_nodes.len(), 2);
        assert_eq!(w.pods[0].node, "w1");
    }

    #[test]
    fn parses_the_vip_section() {
        let w = parse_probe("@@ok\n@@master\n@@vip\naddr 10.10.0.10\nheld\n");
        assert_eq!(w.vip.as_deref(), Some("10.10.0.10"));
        assert!(w.vip_held && !w.vip_balanced);
    }

    #[test]
    fn empty_probe_means_unreachable() {
        let w = parse_probe("ssh: connect to host x port 22: Connection timed out");
        assert!(!w.reachable && !w.docker && w.k8s.is_none());
    }
}
