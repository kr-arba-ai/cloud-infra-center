//! 실행 설정. 환경 변수가 없으면 이 랩 환경에 맞는 기본값을 쓴다.

use std::{net::SocketAddr, path::PathBuf};

pub struct Config {
    /// 서버가 열 주소. 환경 변수 `CIC_ADDR`.
    /// 통합 구축 콘솔은 실제 인프라를 바꾸므로 기본값은 이 PC에서만 접속되는 127.0.0.1 이다.
    pub bind_address: SocketAddr,
    /// 정적 파일(css/폰트) 디렉터리. 환경 변수 `CIC_STATIC_DIR` (기본 ./static)
    pub static_dir: PathBuf,
    /// OpenStack 명령을 실행할 컨트롤러의 SSH 대상. `CIC_CONTROLLER_SSH` (기본 arba@192.168.1.101)
    pub controller_ssh: String,
    /// 콘솔이 다루는 OpenStack 프로젝트. 이 프로젝트 밖의 자원은 건드리지 않는다. `CIC_OS_PROJECT`
    pub openstack_project: String,
    /// 콘솔이 만든 VM 안에 접속할 때 쓰는 계정. `CIC_VM_USER` (Ubuntu 클라우드 이미지 기본값)
    pub vm_user: String,
    /// 콘솔 상태(VM 역할 등)를 저장할 파일. `CIC_STATE_FILE`
    pub state_file: PathBuf,
}

impl Config {
    pub fn from_env() -> Self {
        let text =
            |key: &str, default: &str| std::env::var(key).unwrap_or_else(|_| default.to_string());
        let bind_address = std::env::var("CIC_ADDR")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 8090)));
        Self {
            bind_address,
            static_dir: PathBuf::from(text("CIC_STATIC_DIR", "static")),
            controller_ssh: text("CIC_CONTROLLER_SSH", "arba@192.168.1.101"),
            openstack_project: text("CIC_OS_PROJECT", "arba"),
            vm_user: text("CIC_VM_USER", "ubuntu"),
            state_file: PathBuf::from(text("CIC_STATE_FILE", "data/console-state.json")),
        }
    }
}
