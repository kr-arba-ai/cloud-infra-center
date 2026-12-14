//! HAProxy 부하분산: 하위 서버에 요청을 나눠 주는 VM(1~2대)과, 2대일 때 VIP 를 넘겨받는 keepalived.
//! 설정은 따로 저장하지 않고 VM 안의 설정 파일을 조사해서 읽는다.
//! 스크립트에 들어가는 값은 VM 이름(안전한 문자), IPv4 주소, 포트 번호뿐이다.

use std::net::Ipv4Addr;

use super::{docker::HEADER, openstack};

/// VIP 를 예약해 두는 Neutron 포트 이름.
pub const VIP_PORT: &str = "cic-lb-vip";

/// 하위 서버 한 대.
#[derive(Clone, Debug)]
pub struct Server {
    pub name: String,
    pub address: Ipv4Addr,
}

/// 조사로 읽은 HAProxy 한 대의 상태.
#[derive(Clone, Default, Debug)]
pub struct LbInfo {
    /// haproxy 서비스가 돌고 있는가
    pub active: bool,
    /// 요청을 받는 포트
    pub port: u16,
    /// keepalived 의 VIP(2대 구성일 때)
    pub vip: Option<String>,
    /// 지금 이 VM 이 VIP 를 가지고 있는가
    pub held: bool,
    pub backends: Vec<Backend>,
}

/// 설정 파일의 `server` 줄 하나와, 상태 확인 결과.
#[derive(Clone, Default, Debug)]
pub struct Backend {
    pub name: String,
    pub address: String,
    pub port: u16,
    /// haproxy 가 알려 준 상태가 DOWN 이 아니면 true (확인 전 포함)
    pub up: bool,
}

/// VM 조사 스크립트에 덧붙이는 구역. `bash -se` 로 실행되므로 실패해도 멈추지 않게 쓴다.
pub const PROBE_PART: &str = r#"
if command -v haproxy >/dev/null 2>&1 && sudo test -f /etc/haproxy/haproxy.cfg; then
  echo "@@haproxy"
  if systemctl is-active --quiet haproxy; then echo active; fi
  sudo awk '$1=="bind"{n=split($2,a,":"); print "bind " a[n]} $1=="server"{print "server " $2 " " $3}' /etc/haproxy/haproxy.cfg || true
  sudo python3 - <<'PY' 2>/dev/null || true
import socket
s = socket.socket(socket.AF_UNIX); s.settimeout(3); s.connect('/run/haproxy/admin.sock'); s.sendall(b'show stat\n')
data = b''
while True:
    part = s.recv(65536)
    if not part: break
    data += part
rows = data.decode().splitlines()
head = rows[0].lstrip('# ').split(',')
for row in rows[1:]:
    f = dict(zip(head, row.split(',')))
    if f.get('svname') not in (None, '', 'FRONTEND', 'BACKEND'):
        print('stat', f['svname'], f.get('status', '').split(' ')[0])
PY
  if sudo test -f /etc/keepalived/keepalived.conf; then
    V=$(sudo awk '/virtual_ipaddress/{f=1;next} f&&/}/{f=0} f&&NF{split($1,a,"/"); print a[1]; exit}' /etc/keepalived/keepalived.conf || true)
    if [ -n "$V" ]; then
      echo "vip $V"
      if ip -4 -o addr show | grep -qF " $V/"; then echo held; fi
    fi
  fi
fi
"#;

/// `@@haproxy` 구역의 한 줄을 반영한다.
pub fn parse_line(info: &mut LbInfo, line: &str) {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["active"] => info.active = true,
        ["held"] => info.held = true,
        ["vip", ip] => info.vip = Some((*ip).to_string()),
        ["bind", port] => info.port = port.parse().unwrap_or(info.port),
        ["server", name, target] => {
            if let Some((address, port)) = target.rsplit_once(':') {
                info.backends.push(Backend {
                    name: (*name).to_string(),
                    address: address.to_string(),
                    port: port.parse().unwrap_or(80),
                    up: true,
                });
            }
        }
        ["stat", name, status] => {
            if let Some(b) = info.backends.iter_mut().find(|b| b.name == *name) {
                b.up = *status != "DOWN";
            }
        }
        _ => {}
    }
}

fn config(listen: u16, port: u16, servers: &[Server]) -> Option<String> {
    let mut text = format!(
        "# 통합 구축 콘솔이 만든 설정
global
    log /dev/log local0
    stats socket /run/haproxy/admin.sock mode 660 level admin
    user haproxy
    group haproxy
    daemon

defaults
    log global
    mode http
    option httplog
    option redispatch
    retries 3
    timeout connect 5s
    timeout client 50s
    timeout server 50s

frontend cic_in
    bind *:{listen}
    default_backend cic_servers

backend cic_servers
    balance roundrobin
    option httpchk GET /
    default-server inter 2s fall 2 rise 2
"
    );
    for s in servers {
        let name = openstack::shell_word_checked(&s.name)?;
        text.push_str(&format!("    server {name} {}:{port} check\n", s.address));
    }
    Some(text)
}

/// HAProxy VM 에서: 설치(없으면) → 설정 파일 쓰기 → 문법 검사 → 서비스 (다시) 시작.
/// 처음 있던 설정 파일은 `.cic-orig` 로 남겨 둔다.
pub fn setup_script(listen: u16, port: u16, servers: &[Server]) -> Option<String> {
    let config = config(listen, port, servers)?;
    Some(format!(
        "{HEADER}apt_idle
command -v haproxy >/dev/null 2>&1 || {{ sudo apt-get -o DPkg::Lock::Timeout=180 update -qq; sudo apt-get -o DPkg::Lock::Timeout=180 install -y -qq haproxy; }}
sudo test -f /etc/haproxy/haproxy.cfg.cic-orig || sudo cp /etc/haproxy/haproxy.cfg /etc/haproxy/haproxy.cfg.cic-orig
sudo tee /etc/haproxy/haproxy.cfg >/dev/null <<'EOF'
{config}EOF
sudo haproxy -c -f /etc/haproxy/haproxy.cfg
sudo systemctl enable haproxy
sudo systemctl reload-or-restart haproxy
"
    ))
}

/// HAProxy VM 에서: keepalived 설치 → VIP 설정. 1번(master)이 평소에 VIP 를 갖는다.
/// 서버 둘은 유니캐스트로 서로를 확인한다(가상 네트워크에서 멀티캐스트에 기대지 않는다).
pub fn keepalived_script(vip: Ipv4Addr, own: Ipv4Addr, peer: Ipv4Addr, master: bool) -> String {
    let (state, priority) = if master {
        ("MASTER", 101)
    } else {
        ("BACKUP", 100)
    };
    format!(
        "{HEADER}apt_idle
command -v keepalived >/dev/null 2>&1 || sudo apt-get -o DPkg::Lock::Timeout=180 install -y -qq keepalived
IF=$(ip -4 route show default | awk '{{print $5; exit}}')
sudo tee /etc/keepalived/keepalived.conf >/dev/null <<EOF
global_defs {{
    enable_script_security
    script_user root
}}
vrrp_script chk_haproxy {{
    script \"/usr/bin/systemctl is-active --quiet haproxy\"
    interval 2
}}
vrrp_instance CIC_LB {{
    state {state}
    interface $IF
    virtual_router_id 60
    priority {priority}
    unicast_src_ip {own}
    unicast_peer {{
        {peer}
    }}
    virtual_ipaddress {{
        {vip}/24
    }}
    track_script {{
        chk_haproxy
    }}
}}
EOF
sudo systemctl enable keepalived
sudo systemctl restart keepalived
"
    )
}

/// 하위 서버에서: 그 포트에서 듣는 것이 없으면 서버 이름을 보여 주는 시험용 nginx 를 설치한다(80 포트 전용).
pub fn test_web_script() -> String {
    format!(
        "{HEADER}{{ set +x; }} 2>/dev/null
if sudo ss -ltn | awk '{{print $4}}' | grep -q ':80$'; then
  echo '→ 이미 80 포트에서 서비스 중이라 그대로 둡니다'
else
  set -x
  apt_idle
  sudo apt-get -o DPkg::Lock::Timeout=180 update -qq
  sudo apt-get -o DPkg::Lock::Timeout=180 install -y -qq nginx
  hostname | sudo tee /var/www/html/index.html
fi
"
    )
}

/// HAProxy VM 에서 haproxy 와 keepalived 를 지운다.
pub fn uninstall_script() -> String {
    format!(
        "{HEADER}apt_idle
PKGS=haproxy
if dpkg -s keepalived >/dev/null 2>&1; then PKGS=\"$PKGS keepalived\"; fi
sudo apt-get -o DPkg::Lock::Timeout=180 purge -y -qq $PKGS
sudo rm -f /etc/haproxy/haproxy.cfg.cic-orig /etc/keepalived/keepalived.conf
"
    )
}

/// 컨트롤러에서: VIP 포트에 Floating IP 를 붙인다(이미 있으면 그대로).
pub fn floating_script(project: &str, vip: Ipv4Addr) -> String {
    format!(
        "{}set -e
FIP=$(openstack floating ip list -f json | python3 -c 'import json,sys; print(next((f[\"Floating IP Address\"] for f in json.load(sys.stdin) if f.get(\"Fixed IP Address\") == sys.argv[1]), \"\"))' {vip})
if [ -z \"$FIP\" ]; then
  echo '$ openstack floating ip create --port {VIP_PORT} arba-ext'
  FIP=$(openstack floating ip create --port {VIP_PORT} arba-ext -f value -c floating_ip_address)
fi
echo \"→ 외부 접속 주소: $FIP\"
",
        openstack::project_prelude(project)
    )
}

/// 컨트롤러에서: VIP 에 붙인 Floating IP 와 예약 포트를 지운다.
pub fn release_script(project: &str, vip: Ipv4Addr) -> String {
    format!(
        "{}set -e
FIP=$(openstack floating ip list -f json | python3 -c 'import json,sys; print(next((f[\"Floating IP Address\"] for f in json.load(sys.stdin) if f.get(\"Fixed IP Address\") == sys.argv[1]), \"\"))' {vip})
if [ -n \"$FIP\" ]; then echo \"$ openstack floating ip delete $FIP\"; openstack floating ip delete $FIP; fi
if openstack port show {VIP_PORT} >/dev/null 2>&1; then echo '$ openstack port delete {VIP_PORT}'; openstack port delete {VIP_PORT}; fi
",
        openstack::project_prelude(project)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn servers() -> Vec<Server> {
        vec![Server {
            name: "web-1".into(),
            address: "10.10.0.117".parse().unwrap(),
        }]
    }

    fn bash_accepts(script: &str) -> bool {
        use std::io::Write;
        let Ok(mut child) = std::process::Command::new("bash")
            .arg("-n")
            .stdin(std::process::Stdio::piped())
            .spawn()
        else {
            return true;
        };
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        child.wait().unwrap().success()
    }

    #[test]
    fn scripts_are_valid_bash_and_list_the_servers() {
        let vip = "10.10.0.20".parse().unwrap();
        let own = "10.10.0.63".parse().unwrap();
        let setup = setup_script(80, 8080, &servers()).unwrap();
        assert!(setup.contains("server web-1 10.10.0.117:8080 check"));
        for script in [
            setup,
            keepalived_script(vip, own, own, true),
            test_web_script(),
            uninstall_script(),
            floating_script("arba", vip),
            release_script("arba", vip),
            PROBE_PART.to_string(),
        ] {
            assert!(bash_accepts(&script), "{script}");
        }
    }

    #[test]
    fn unsafe_server_names_are_rejected() {
        let bad = vec![Server {
            name: "a;rm".into(),
            address: "10.0.0.1".parse().unwrap(),
        }];
        assert!(setup_script(80, 80, &bad).is_none());
    }

    #[test]
    fn parses_probe_lines() {
        let mut info = LbInfo::default();
        for line in [
            "active",
            "bind 80",
            "server web-1 10.10.0.117:80",
            "server web-2 10.10.0.98:80",
            "stat web-1 UP",
            "stat web-2 DOWN",
            "vip 10.10.0.20",
            "held",
        ] {
            parse_line(&mut info, line);
        }
        assert!(info.active && info.held && info.port == 80);
        assert_eq!(info.vip.as_deref(), Some("10.10.0.20"));
        assert!(info.backends[0].up && !info.backends[1].up);
    }
}
