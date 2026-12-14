//! 용어 사전. 템플릿에서 카드 목록으로 그려진다.

pub struct Term {
    pub name: &'static str,
    pub meaning: &'static str,
}

pub const OPENSTACK_TERMS: &[Term] = &[
    Term {
        name: "Project",
        meaning: "자원을 묶는 테넌트 단위",
    },
    Term {
        name: "Flavor",
        meaning: "vCPU·RAM·디스크 사양 템플릿",
    },
    Term {
        name: "Image",
        meaning: "VM 부팅용 디스크 템플릿",
    },
    Term {
        name: "Security Group",
        meaning: "VM 방화벽 규칙",
    },
    Term {
        name: "Floating IP",
        meaning: "외부에서 접속하는 공인 IP",
    },
    Term {
        name: "Keypair",
        meaning: "SSH 접속용 키",
    },
];

pub const DOCKER_TERMS: &[Term] = &[
    Term {
        name: "Image",
        meaning: "읽기 전용 실행 템플릿",
    },
    Term {
        name: "Container",
        meaning: "이미지를 실행한 프로세스",
    },
    Term {
        name: "Volume",
        meaning: "컨테이너 밖 영구 저장소",
    },
    Term {
        name: "Network",
        meaning: "컨테이너 간 통신 구간",
    },
];

pub const KUBERNETES_OBJECTS: &[Term] = &[
    Term {
        name: "Pod",
        meaning: "컨테이너 1개 이상의 최소 실행 단위",
    },
    Term {
        name: "Deployment",
        meaning: "Pod 개수 유지, 롤링 업데이트",
    },
    Term {
        name: "Service",
        meaning: "Pod 묶음에 고정 접속 주소 제공",
    },
];

/// 명령어 한 줄과 설명. 치트시트 표에 쓴다.
pub struct CommandRow {
    pub purpose: &'static str,
    pub command: &'static str,
}

pub const OPENSTACK_VM_COMMANDS: &[CommandRow] = &[
    CommandRow {
        purpose: "VM 생성",
        command: "openstack server create --flavor <flavor> --image <image> --network <net> --key-name <key> <이름>",
    },
    CommandRow {
        purpose: "목록·상세",
        command: "openstack server list / openstack server show <이름>",
    },
    CommandRow {
        purpose: "중지 / 시작",
        command: "openstack server stop <이름> / openstack server start <이름>",
    },
    CommandRow {
        purpose: "재부팅",
        command: "openstack server reboot --soft <이름>",
    },
    CommandRow {
        purpose: "사양 변경",
        command: "openstack server resize --flavor <새 flavor> <이름> && openstack server resize confirm <이름>",
    },
    CommandRow {
        purpose: "다른 노드로 이동",
        command: "openstack server migrate --live-migration <이름>",
    },
    CommandRow {
        purpose: "콘솔 접속",
        command: "openstack console url show <이름>",
    },
    CommandRow {
        purpose: "스냅샷",
        command: "openstack server image create --name <이미지 이름> <이름>",
    },
    CommandRow {
        purpose: "Floating IP 연결",
        command: "openstack floating ip create <외부망> && openstack server add floating ip <이름> <IP>",
    },
    CommandRow {
        purpose: "삭제",
        command: "openstack server delete <이름>",
    },
];

pub const OPENSTACK_NODE_COMMANDS: &[CommandRow] = &[
    CommandRow {
        purpose: "컴퓨트 노드 상태",
        command: "openstack compute service list",
    },
    CommandRow {
        purpose: "하이퍼바이저 자원",
        command: "openstack hypervisor list && openstack hypervisor show <노드>",
    },
    CommandRow {
        purpose: "네트워크 에이전트",
        command: "openstack network agent list",
    },
    CommandRow {
        purpose: "점검 전 스케줄 제외",
        command: "openstack compute service set --disable --disable-reason maintenance <노드> nova-compute",
    },
    CommandRow {
        purpose: "점검 후 복귀",
        command: "openstack compute service set --enable <노드> nova-compute",
    },
    CommandRow {
        purpose: "컴퓨트 노드 추가",
        command: "inventory의 [compute]에 노드 추가 → kolla-ansible deploy -i multinode --limit <노드>",
    },
];

pub const DOCKER_CONTAINER_COMMANDS: &[CommandRow] = &[
    CommandRow {
        purpose: "실행",
        command: "docker run -d --name web -p 8080:3000 myapp:1.0",
    },
    CommandRow {
        purpose: "목록",
        command: "docker ps -a",
    },
    CommandRow {
        purpose: "중지 / 시작",
        command: "docker stop web / docker start web",
    },
    CommandRow {
        purpose: "로그",
        command: "docker logs -f web",
    },
    CommandRow {
        purpose: "내부 접속",
        command: "docker exec -it web sh",
    },
    CommandRow {
        purpose: "삭제",
        command: "docker rm -f web",
    },
    CommandRow {
        purpose: "이미지 정리",
        command: "docker image prune -a",
    },
];

pub const KUBECTL_COMMANDS: &[CommandRow] = &[
    CommandRow {
        purpose: "노드 확인",
        command: "kubectl get nodes",
    },
    CommandRow {
        purpose: "Pod 배치 확인",
        command: "kubectl get pods -o wide",
    },
    CommandRow {
        purpose: "개수 변경(스케일)",
        command: "kubectl scale deployment web --replicas=5",
    },
    CommandRow {
        purpose: "롤링 업데이트",
        command: "kubectl set image deployment/web nginx=nginx:1.27",
    },
    CommandRow {
        purpose: "롤백",
        command: "kubectl rollout undo deployment/web",
    },
    CommandRow {
        purpose: "로그·상세",
        command: "kubectl logs <pod> && kubectl describe pod <pod>",
    },
];
