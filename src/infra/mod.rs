//! 실제 인프라와 닿는 계층. 화면(views)은 여기의 결과만 읽는다.
//!
//! - `exec`       : SSH로 원격 스크립트를 실행하고 출력을 한 줄씩 흘려보낸다
//! - `console`    : 작업(Job) 로그와 클라우드 상태 캐시를 쥔 공유 객체
//! - `openstack`  : 상태 조회 스크립트와 파서, VM 작업 스크립트
//! - `workload`   : VM 안에서 도는 것(Docker 컨테이너, K8s 노드·Pod)을 조사하는 probe
//! - `docker`     : Docker 설치·컨테이너 작업 스크립트
//! - `haproxy`    : HAProxy 부하분산 + keepalived VIP 스크립트
//! - `kubernetes` : kubeadm 클러스터 구축·앱 배포 스크립트

pub mod console;
pub mod docker;
pub mod dockerfile;
pub mod exec;
pub mod github;
pub mod haproxy;
pub mod kubernetes;
pub mod kubevip;
pub mod openstack;
pub mod workload;
