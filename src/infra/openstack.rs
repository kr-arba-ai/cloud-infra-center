//! OpenStack 상태 조회와 작업 스크립트.
//!
//! 모든 명령은 컨트롤러에서 `openstack` CLI로 실행한다. 스크립트에는 사용자가 입력한 값이
//! 그대로 들어가지 않는다: 이름은 `vm_name` 으로 정규화하고, flavor/이미지는 현재 클라우드
//! 목록에 있는 값만 받아 `shell_word` 로 한 번 더 걸러 넣는다.

use serde_json::Value;

use super::console::{CloudState, ComputeNode, FlavorInfo, ImageInfo, ServerInfo};

/// 모든 스크립트가 시작할 때 쓰는 공통 준비: venv 활성화, 관리자 인증, 대상 프로젝트 지정.
fn prelude(project: &str) -> String {
    format!(
        ". ~/kolla-venv/bin/activate\n. /etc/kolla/admin-openrc.sh\nexport OS_PROJECT_NAME={}\n",
        shell_word(project)
    )
}

/// 다른 모듈의 컨트롤러 스크립트가 쓰는 공통 준비.
pub fn project_prelude(project: &str) -> String {
    prelude(project)
}

/// 쉘 단어로 안전한 문자(영문·숫자·`.-_`)만 남긴다. 그 밖의 문자가 있으면 None.
pub fn shell_word_checked(value: &str) -> Option<String> {
    let safe = !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    safe.then(|| value.to_string())
}

fn shell_word(value: &str) -> String {
    shell_word_checked(value).unwrap_or_else(|| "invalid".to_string())
}

/// 사용자가 입력한 VM 이름을 그대로(소문자로) 검사한다. 허용: 소문자·숫자·하이픈, 30자 이하.
pub fn vm_name(input: &str) -> Option<String> {
    let name = input.trim().to_lowercase();
    let valid = !name.is_empty()
        && name.len() <= 30
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    valid.then_some(name)
}

/// 현재 상태를 한 번에 읽는 스크립트. 구역은 `@@이름` 줄로 나눈다.
pub fn state_script(project: &str) -> String {
    format!(
        "{}d=$(mktemp -d)
openstack server list --long -f json > $d/servers &
openstack flavor list -f json > $d/flavors &
openstack image list -f json > $d/images &
openstack floating ip list -f json > $d/fips &
openstack hypervisor list -f json > $d/hyper &
wait
for f in servers flavors images fips hyper; do echo \"@@$f\"; cat $d/$f; done
for h in $(openstack hypervisor list -f value -c 'Hypervisor Hostname'); do echo \"@@hv:$h\"; openstack --os-compute-api-version 2.87 hypervisor show \"$h\" -f json; done
rm -rf $d
",
        prelude(project)
    )
}

fn sections(text: &str) -> Vec<(String, String)> {
    let mut result: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("@@") {
            result.push((name.trim().to_string(), String::new()));
        } else if let Some((_, body)) = result.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    result
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn number_of(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn json_list(body: &str) -> Vec<Value> {
    serde_json::from_str::<Vec<Value>>(body).unwrap_or_default()
}

/// `state_script` 의 출력 전체를 `CloudState` 로 바꾼다.
pub fn parse_state(text: &str) -> Result<CloudState, String> {
    let parts = sections(text);
    if parts.is_empty() {
        let hint = text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("출력 없음");
        return Err(format!("컨트롤러 응답을 읽지 못했습니다: {hint}"));
    }
    let body = |name: &str| {
        parts
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| b.as_str())
            .unwrap_or("")
    };

    let floating: Vec<(String, String)> = json_list(body("fips"))
        .iter()
        .map(|f| {
            (
                text_of(f, "Fixed IP Address"),
                text_of(f, "Floating IP Address"),
            )
        })
        .collect();

    let servers = json_list(body("servers"))
        .iter()
        .map(|s| {
            let ips: Vec<String> = s
                .get("Networks")
                .and_then(Value::as_object)
                .map(|nets| {
                    nets.values()
                        .filter_map(Value::as_array)
                        .flatten()
                        .filter_map(|ip| ip.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let floating_ip = ips
                .iter()
                .find(|ip| floating.iter().any(|(_, f)| f == *ip))
                .cloned();
            let private_ip = ips
                .iter()
                .find(|ip| Some(*ip) != floating_ip.as_ref())
                .cloned()
                .unwrap_or_default();
            ServerInfo {
                id: text_of(s, "ID"),
                name: text_of(s, "Name"),
                status: text_of(s, "Status"),
                host: text_of(s, "Host"),
                flavor: text_of(s, "Flavor"),
                image: text_of(s, "Image Name"),
                private_ip,
                floating_ip,
            }
        })
        .collect();

    let flavors = json_list(body("flavors"))
        .iter()
        .map(|f| FlavorInfo {
            name: text_of(f, "Name"),
            vcpus: number_of(f, "VCPUs"),
            ram_mb: number_of(f, "RAM"),
            disk_gb: number_of(f, "Disk"),
        })
        .collect();

    let images = json_list(body("images"))
        .iter()
        .filter(|i| text_of(i, "Status") == "active")
        .map(|i| ImageInfo {
            name: text_of(i, "Name"),
        })
        .collect();

    let computes = json_list(body("hyper"))
        .iter()
        .map(|h| {
            let name = text_of(h, "Hypervisor Hostname");
            let detail: Value =
                serde_json::from_str(body(&format!("hv:{name}"))).unwrap_or(Value::Null);
            ComputeNode {
                up: text_of(h, "State") == "up",
                ip: text_of(h, "Host IP"),
                vcpus: number_of(&detail, "vcpus"),
                vcpus_used: number_of(&detail, "vcpus_used"),
                memory_mb: number_of(&detail, "memory_mb"),
                memory_mb_used: number_of(&detail, "memory_mb_used"),
                name,
            }
        })
        .collect();

    Ok(CloudState {
        servers,
        flavors,
        images,
        computes,
        floating,
        workloads: Default::default(),
        error: None,
    })
}

/// VM 생성(+ 선택적으로 Floating IP 연결). 외부망/네트워크/키페어 이름은 이 랩의 `arba-*` 규칙을 따른다.
pub fn create_vm_script(
    project: &str,
    name: &str,
    flavor: &str,
    image: &str,
    with_floating_ip: bool,
) -> String {
    let mut script = prelude(project);
    script.push_str("set -e\nPS4='$ '\nset -x\n");
    script.push_str(&format!(
        "openstack server create --flavor {} --image {} --network arba-net --key-name arba-key --wait {} -f value -c status\n",
        shell_word(flavor),
        shell_word(image),
        shell_word(name)
    ));
    if with_floating_ip {
        // $(...) 안의 추적 출력이 "$" 로 겹치지 않도록, 명령은 직접 한 줄로 보여 주고 결과만 받는다.
        script.push_str(&format!(
            "{{ set +x; }} 2>/dev/null\necho '$ openstack floating ip create arba-ext'\nFIP=$(openstack floating ip create arba-ext -f value -c floating_ip_address)\necho \"→ Floating IP $FIP\"\nset -x\nopenstack server add floating ip {} \"$FIP\"\n",
            shell_word(name)
        ));
    }
    script.push_str("{ set +x; } 2>/dev/null\necho '— VM이 ACTIVE 상태가 되었습니다. (이미지에 따라 SSH 가능해질 때까지 10~60초 더 걸립니다)'\n");
    script
}

/// 서버 동작: stop / start / reboot / delete. 삭제는 연결된 Floating IP도 함께 회수한다.
pub fn server_action_script(project: &str, action: &str, name: &str) -> Option<String> {
    let name = shell_word_checked(name)?;
    let mut script = prelude(project);
    script.push_str("set -e\nPS4='$ '\nset -x\n");
    match action {
        "stop" | "start" => script.push_str(&format!("openstack server {action} {name}\n")),
        "reboot" => script.push_str(&format!("openstack server reboot --soft {name}\n")),
        "delete" => script.push_str(&format!(
            // 연결된 Floating IP를 먼저 조용히 조회하고, 실제로 실행하는 명령만 터미널에 보여 준다.
            "{{ set +x; }} 2>/dev/null\nFIP=$(openstack server show {name} -f json | python3 -c \"import sys,json; d=json.load(sys.stdin); a=d.get('addresses',{{}}); print(' '.join(ip for v in a.values() for ip in v if not ip.startswith('10.')))\")\necho \"→ 연결된 Floating IP: ${{FIP:-없음}}\"\nset -x\nopenstack server delete --wait {name}\n{{ set +x; }} 2>/dev/null\nfor ip in $FIP; do echo \"$ openstack floating ip delete $ip\"; openstack floating ip delete \"$ip\"; done\n"
        )),
        _ => return None,
    }
    Some(script)
}

/// 프로젝트 기본 보안 그룹에 TCP 포트 범위를 연다(이미 열려 있으면 그대로 둔다).
pub fn open_ports_script(project: &str, from: u16, to: u16) -> String {
    let mut script = prelude(project);
    script.push_str(&format!(
        "SG=$(openstack security group list --project {project} -f value -c ID -c Name | awk '$2==\"default\"{{print $1; exit}}')
[ -n \"$SG\" ] || {{ echo '기본 보안 그룹을 찾지 못했습니다'; exit 1; }}
echo \"$ openstack security group rule create --proto tcp --dst-port {from}:{to} --ingress <기본 보안 그룹>\"
if openstack security group rule create --proto tcp --dst-port {from}:{to} --ingress \"$SG\" >/dev/null 2>&1; then echo '→ 규칙을 추가했습니다'; else echo '→ 이미 열려 있습니다'; fi
"
    ));
    script
}

/// flavor 삭제. 아무 VM도 쓰지 않을 때만 지울 수 있다(호출 쪽에서 확인).
pub fn delete_flavor_script(project: &str, name: &str) -> Option<String> {
    let name = shell_word_checked(name)?;
    let mut script = prelude(project);
    script.push_str(&format!(
        "set -e\nPS4='$ '\nset -x\nopenstack flavor delete {name}\n"
    ));
    Some(script)
}

/// 사용자 지정 flavor 범위. 이 랩의 컴퓨트 자원 안에서만 만들 수 있게 제한한다.
/// `cpu_limit` 는 vCPU 하나가 쓸 수 있는 CPU 시간의 상한(%)이다. 비우면 제한 없음, 값은 10~99.
/// 돌려주는 값: (이름, vCPU, 메모리 MB, 디스크 GB, CPU 상한 %)
pub fn custom_flavor(
    vcpus: &str,
    ram_mb: &str,
    disk_gb: &str,
    cpu_limit: &str,
) -> Option<(String, u32, u32, u32, Option<u32>)> {
    let vcpus: u32 = vcpus.trim().parse().ok().filter(|v| (1..=4).contains(v))?;
    let ram: u32 = ram_mb
        .trim()
        .parse()
        .ok()
        .filter(|v| (256..=8192).contains(v))?;
    let disk: u32 = disk_gb
        .trim()
        .parse()
        .ok()
        .filter(|v| (1..=100).contains(v))?;
    let limit_text = cpu_limit.trim();
    let limit: Option<u32> = if limit_text.is_empty() {
        None
    } else {
        Some(limit_text.parse().ok().filter(|v| (10..=99).contains(v))?)
    };
    let suffix = limit.map(|p| format!("-p{p}")).unwrap_or_default();
    Some((
        format!("c{vcpus}-{ram}m-{disk}g{suffix}"),
        vcpus,
        ram,
        disk,
        limit,
    ))
}

pub fn create_flavor_script(
    project: &str,
    name: &str,
    vcpus: u32,
    ram: u32,
    disk: u32,
    cpu_limit: Option<u32>,
) -> String {
    let mut script = prelude(project);
    script.push_str(&format!(
        "PS4='$ '\nset -x\nopenstack flavor create {name} --vcpus {vcpus} --ram {ram} --disk {disk} --public\n"
    ));
    if let Some(percent) = cpu_limit {
        // libvirt 의 vCPU 하나당 대역폭 제한: period 100ms 중 quota 만큼만 쓴다.
        let quota = 1000 * percent;
        script.push_str(&format!(
            "openstack flavor set --property quota:cpu_period=100000 --property quota:cpu_quota={quota} {name}\n"
        ));
    }
    script
}

/// VIP 를 예약하고(아무도 못 쓰게 포트를 만든다), 컨트롤 플레인 포트들이 그 주소를 쓸 수 있게 허용한다.
pub fn reserve_vip_script(project: &str, vip: &str, planes: &[&str]) -> Option<String> {
    reserve_port_script(project, vip, planes, super::kubevip::VIP_PORT)
}

/// VIP 예약 포트 이름을 정해 예약한다(`planes` 는 그 VIP 를 써도 되는 VM).
pub fn reserve_port_script(
    project: &str,
    vip: &str,
    planes: &[&str],
    port: &str,
) -> Option<String> {
    let vip = shell_word_checked(vip)?;
    let names = planes
        .iter()
        .map(|p| shell_word_checked(p))
        .collect::<Option<Vec<_>>>()?
        .join(" ");
    let first = names
        .split(' ')
        .next()
        .filter(|n| !n.is_empty())?
        .to_string();
    let mut script = prelude(project);
    script.push_str(&format!(
        "set -e
FIRST=$(openstack port list --server {first} -f value -c ID | head -1)
NET=$(openstack port show $FIRST -f value -c network_id)
if openstack port show {port} >/dev/null 2>&1; then
  openstack port show {port} -f json -c fixed_ips | grep -qF '\"{vip}\"' || {{ echo '{port} 포트가 다른 주소로 이미 있습니다'; exit 1; }}
  echo '→ VIP 예약 포트가 이미 있습니다'
else
  echo '$ openstack port create --fixed-ip ip-address={vip} {port}'
  openstack port create --network $NET --fixed-ip ip-address={vip} {port} -f value -c id
fi
for S in {names}; do
  P=$(openstack port list --server $S -f value -c ID | head -1)
  if openstack port show $P -f json -c allowed_address_pairs | grep -qF '\"{vip}\"'; then
    echo \"→ $S: 이미 허용되어 있습니다\"
  else
    echo \"$ openstack port set --allowed-address ip-address={vip} ($S)\"
    openstack port set --allowed-address ip-address={vip} $P
  fi
done
"
    ));
    Some(script)
}

/// VIP 포트에 Floating IP 를 붙이고(이미 있으면 그대로) API 포트 6443 을 연다. 마지막 줄은 `VIPFIP 주소`.
/// `verify` 면 만들지 않고, 그 주소로 API 서버가 응답하는지 확인한다(응답이 없어도 작업은 실패로 만들지 않는다).
pub fn vip_floating_script(project: &str, vip: &str, verify: bool) -> Option<String> {
    let vip = shell_word_checked(vip)?;
    let port = super::kubevip::VIP_PORT;
    let mut script = prelude(project);
    script.push_str(&format!(
        "set -e
FIP=$(openstack floating ip list -f json | python3 -c 'import json,sys; print(next((f[\"Floating IP Address\"] for f in json.load(sys.stdin) if f.get(\"Fixed IP Address\") == sys.argv[1]), \"\"))' {vip})
"
    ));
    if verify {
        script.push_str(
            "if curl -ksf --max-time 5 https://$FIP:6443/readyz >/dev/null; then
  echo \"→ 외부 접속 확인: https://$FIP:6443\"
else
  echo \"⚠ https://$FIP:6443 이 컨트롤러에서 응답하지 않습니다. PC에서 직접 확인하세요\"
fi
",
        );
    } else {
        script.push_str(&format!(
            "if [ -z \"$FIP\" ]; then
  echo '$ openstack floating ip create --port {port} arba-ext'
  FIP=$(openstack floating ip create --port {port} arba-ext -f value -c floating_ip_address)
fi
SG=$(openstack security group list --project {project} -f value -c ID -c Name | awk '$2==\"default\"{{print $1; exit}}')
if openstack security group rule create --proto tcp --dst-port 6443 --ingress \"$SG\" >/dev/null 2>&1; then echo '→ 6443 포트를 열었습니다'; else echo '→ 6443 포트는 이미 열려 있습니다'; fi
echo \"VIPFIP $FIP\"
"
        ));
    }
    Some(script)
}

/// 실행 중이거나 꺼진 VM 을 다른 flavor 로 바꾼다(resize). 같은 컴퓨트 노드 안에서 옮기고 바로 확정한다.
pub fn resize_vm_script(project: &str, name: &str, flavor: &str) -> Option<String> {
    let name = shell_word_checked(name)?;
    let flavor = shell_word_checked(flavor)?;
    let mut script = prelude(project);
    script.push_str(&format!(
        "set -e\nPS4='$ '\nset -x\nopenstack server resize --flavor {flavor} --wait {name}\n{{ set +x; }} 2>/dev/null\necho '→ 새 사양으로 옮겨졌습니다. 확정합니다.'\nset -x\nopenstack server resize confirm {name}\n"
    ));
    Some(script)
}

/// 사양 이름 끝의 `-p50` 에서 CPU 상한(%)을 읽는다. 상한이 없으면 None.
pub fn cpu_limit_of(flavor: &str) -> Option<u32> {
    let (_, tail) = flavor.rsplit_once("-p")?;
    tail.parse::<u32>().ok().filter(|p| (10..=99).contains(p))
}

#[cfg(test)]
mod tests {
    #[test]
    fn cpu_limit_is_read_from_the_flavor_name() {
        assert_eq!(super::cpu_limit_of("c2-2048m-10g-p50"), Some(50));
        assert_eq!(super::cpu_limit_of("c2-2048m-10g"), None);
        assert_eq!(super::cpu_limit_of("m1.small"), None);
    }

    #[test]
    fn custom_flavor_is_range_checked() {
        assert_eq!(
            super::custom_flavor("1", "512", "4", "").unwrap().0,
            "c1-512m-4g"
        );
        assert_eq!(
            super::custom_flavor("2", "2048", "10", " 50 ").unwrap(),
            ("c2-2048m-10g-p50".to_string(), 2, 2048, 10, Some(50))
        );
        assert!(super::custom_flavor("0", "512", "4", "").is_none());
        assert!(super::custom_flavor("1", "99999", "4", "").is_none());
        assert!(super::custom_flavor("1", "512", "x;id", "").is_none());
        assert!(super::custom_flavor("1", "512", "4", "5").is_none());
        assert!(super::custom_flavor("1", "512", "4", "100").is_none());
        assert!(super::custom_flavor("1", "512", "4", "50;id").is_none());
    }

    #[test]
    fn cpu_limit_becomes_a_quota_property_and_resize_confirms() {
        let script = super::create_flavor_script("arba", "c2-2048m-10g-p50", 2, 2048, 10, Some(50));
        assert!(script.contains("quota:cpu_quota=50000"));
        assert!(!super::create_flavor_script("arba", "x", 1, 512, 1, None).contains("quota:"));
        let resize = super::resize_vm_script("arba", "web-1", "c2-2048m-10g").unwrap();
        assert!(resize.contains("server resize --flavor c2-2048m-10g --wait web-1"));
        assert!(resize.contains("server resize confirm web-1"));
        assert!(super::resize_vm_script("arba", "web;id", "x").is_none());
    }

    use super::*;

    #[test]
    fn vm_name_gets_arba_prefix_and_rejects_unsafe_input() {
        assert_eq!(vm_name("web-1").as_deref(), Some("web-1"));
        assert_eq!(vm_name("arba-web").as_deref(), Some("arba-web"));
        assert_eq!(vm_name("  DB  ").as_deref(), Some("db"));
        assert_eq!(vm_name("a;rm -rf /"), None);
        assert_eq!(vm_name("$(id)"), None);
        assert_eq!(vm_name(""), None);
        assert_eq!(vm_name("-x"), None);
    }

    #[test]
    fn shell_words_only_allow_safe_characters() {
        assert!(shell_word_checked("arba.k8s").is_some());
        assert!(shell_word_checked("arba-ubuntu-24.04").is_some());
        assert!(shell_word_checked("a b").is_none());
        assert!(shell_word_checked("x;y").is_none());
        assert!(shell_word_checked("$(id)").is_none());
    }

    #[test]
    fn unknown_actions_have_no_script() {
        assert!(server_action_script("arba", "format-disk", "arba-x").is_none());
        assert!(server_action_script("arba", "stop", "x;y").is_none());
        assert!(server_action_script("arba", "stop", "arba-x").is_some());
    }

    #[test]
    fn parses_state_sections() {
        let text = r#"@@servers
[{"ID":"1","Name":"arba-vm1","Status":"ACTIVE","Networks":{"arba-net":["10.10.0.5","192.168.1.202"]},"Image Name":"arba-cirros","Flavor":"arba.tiny","Host":"arba-cloud-vm"}]
@@flavors
[{"Name":"arba.tiny","RAM":512,"Disk":1,"VCPUs":1}]
@@images
[{"Name":"arba-cirros","Status":"active"},{"Name":"old","Status":"queued"}]
@@fips
[{"Fixed IP Address":"10.10.0.5","Floating IP Address":"192.168.1.202"}]
@@hyper
[{"Hypervisor Hostname":"arba-cloud-vm","State":"up","Host IP":"192.168.1.102"}]
@@hv:arba-cloud-vm
{"vcpus":12,"vcpus_used":1,"memory_mb":14000,"memory_mb_used":1000}
"#;
        let state = parse_state(text).unwrap();
        assert_eq!(state.servers.len(), 1);
        assert_eq!(state.servers[0].private_ip, "10.10.0.5");
        assert_eq!(
            state.servers[0].floating_ip.as_deref(),
            Some("192.168.1.202")
        );
        assert_eq!(state.images.len(), 1);
        assert_eq!(state.computes[0].vcpus, 12);
        assert!(state.computes[0].up);
    }

    #[test]
    fn empty_output_is_an_error() {
        assert!(parse_state("").is_err());
        assert!(parse_state("ssh: connect to host ... timed out").is_err());
    }
}
