//! 구축 가이드의 단계 데이터. 공식 문서 기준 명령어이며, 확인일은 각 페이지 하단에 표시한다.

/// 구축 단계 하나. 템플릿은 이 값을 타임라인 카드로 그린다.
pub struct Step {
    /// 상단 진행 칩에 쓰는 짧은 이름
    pub short: &'static str,
    pub title: &'static str,
    pub time: &'static str,
    pub description: &'static str,
    /// "왜 필요한가?" 박스
    pub why: &'static str,
    /// `#` 로 시작하면 주석 줄로 표시된다
    pub commands: &'static [&'static str],
    /// "자주 하는 실수" 박스 (없으면 None)
    pub warning: Option<&'static str>,
}

pub const OPENSTACK_STEPS: &[Step] = &[
    Step {
        short: r####"호스트 준비"####,
        title: r####"호스트 준비 (모든 노드)"####,
        time: r####"20분"####,
        description: r####"OS(Ubuntu LTS)를 설치하고 NIC 2개(관리/외부)를 준비합니다. 시간 동기화와 호스트명을 맞춥니다."####,
        why: r####"OpenStack은 노드 간 통신·인증이 시간과 이름에 민감합니다."####,
        commands: &[
            r####"sudo apt update && sudo apt install -y git python3-dev libffi-dev gcc libssl-dev python3-venv"####,
            r####"sudo hostnamectl set-hostname controller"####,
        ],
        warning: Some(
            r####"노드마다 호스트명이 같거나 시간이 어긋나면 이후 인증 오류가 납니다."####,
        ),
    },
    Step {
        short: r####"Kolla 설치"####,
        title: r####"가상환경과 Kolla-Ansible 설치"####,
        time: r####"10분"####,
        description: r####"파이썬 가상환경을 만들고 Kolla-Ansible과 의존성(Ansible)을 설치합니다."####,
        why: r####"시스템 파이썬을 오염시키지 않고, 배포 도구 버전을 고정하기 위해서입니다."####,
        commands: &[
            r####"python3 -m venv ~/kolla-venv && source ~/kolla-venv/bin/activate"####,
            r####"pip install -U pip"####,
            r####"pip install "git+https://opendev.org/openstack/kolla-ansible@master""####,
            r####"kolla-ansible install-deps"####,
        ],
        warning: Some(r####"릴리스 브랜치(stable/…)와 공식 문서 버전을 반드시 맞추세요."####),
    },
    Step {
        short: r####"설정 파일"####,
        title: r####"inventory · globals.yml 설정"####,
        time: r####"15분"####,
        description: r####"어느 노드가 어떤 역할인지(inventory)와 전역 옵션(globals.yml)을 정의합니다."####,
        why: r####"Ansible이 "누구에게 무엇을 설치할지" 알아야 합니다."####,
        commands: &[
            r####"sudo mkdir -p /etc/kolla && sudo chown $USER:$USER /etc/kolla"####,
            r####"cp -r ~/kolla-venv/share/kolla-ansible/etc_examples/kolla/* /etc/kolla"####,
            r####"cp ~/kolla-venv/share/kolla-ansible/ansible/inventory/multinode ."####,
            r####"# globals.yml 에서 network_interface, kolla_internal_vip_address 등 수정"####,
        ],
        warning: Some(
            r####"network_interface 이름이 실제 NIC와 다르면 prechecks에서 실패합니다."####,
        ),
    },
    Step {
        short: r####"비밀번호"####,
        title: r####"비밀번호 자동 생성"####,
        time: r####"1분"####,
        description: r####"서비스들이 쓸 DB·메시지큐·Keystone 비밀번호를 자동 생성합니다."####,
        why: r####"수십 개 서비스 비밀번호를 수동 관리하지 않기 위해서입니다."####,
        commands: &[r####"kolla-genpwd"####],
        warning: None,
    },
    Step {
        short: r####"bootstrap"####,
        title: r####"bootstrap-servers"####,
        time: r####"15분"####,
        description: r####"각 노드에 Docker 등 사전 패키지와 설정을 적용합니다."####,
        why: r####"Kolla는 OpenStack 서비스를 컨테이너로 돌리므로 노드에 Docker가 필요합니다."####,
        commands: &[r####"kolla-ansible bootstrap-servers -i ./multinode"####],
        warning: None,
    },
    Step {
        short: r####"prechecks"####,
        title: r####"prechecks (사전 점검)"####,
        time: r####"5분"####,
        description: r####"포트 충돌, 설정 누락, 네트워크 문제를 배포 전에 검사합니다."####,
        why: r####"1시간 걸리는 deploy가 중간에 실패하는 일을 막습니다."####,
        commands: &[r####"kolla-ansible prechecks -i ./multinode"####],
        warning: Some(r####"여기서 막히면 deploy 하지 말고 오류부터 해결하세요."####),
    },
    Step {
        short: r####"deploy"####,
        title: r####"deploy (본 배포)"####,
        time: r####"30~90분"####,
        description: r####"컨테이너 이미지를 받아 Keystone, Nova, Neutron … 전 서비스를 기동합니다. 가장 오래 걸리는 단계입니다."####,
        why: r####"실제 OpenStack 서비스가 올라오는 단계입니다."####,
        commands: &[r####"kolla-ansible deploy -i ./multinode"####],
        warning: None,
    },
    Step {
        short: r####"post-deploy"####,
        title: r####"post-deploy · 클라이언트 설치"####,
        time: r####"5분"####,
        description: r####"관리자 인증 파일(admin-openrc.sh)을 만들고 CLI를 설치합니다."####,
        why: r####"이제부터 CLI와 대시보드로 OpenStack을 조작할 수 있습니다."####,
        commands: &[
            r####"kolla-ansible post-deploy"####,
            r####"pip install python-openstackclient"####,
            r####"source /etc/kolla/admin-openrc.sh"####,
            r####"openstack service list"####,
        ],
        warning: None,
    },
    Step {
        short: r####"초기 리소스"####,
        title: r####"이미지 · 네트워크 · Flavor 준비"####,
        time: r####"10분"####,
        description: r####"첫 VM을 만들기 위한 이미지, 네트워크, 보안 그룹을 준비합니다. 이후 노드·VM 관리 → 단계로 이어집니다."####,
        why: r####"VM 생성에는 이미지+Flavor+네트워크 3가지가 반드시 필요합니다."####,
        commands: &[
            r####"openstack image create --file ubuntu-22.04.img --disk-format qcow2 --container-format bare --public ubuntu-22.04"####,
            r####"openstack network create demo-net"####,
            r####"openstack subnet create --network demo-net --subnet-range 10.0.0.0/24 demo-subnet"####,
            r####"openstack flavor create --vcpus 2 --ram 4096 --disk 30 m1.k8s"####,
        ],
        warning: None,
    },
];

pub const DOCKER_STEPS: &[Step] = &[
    Step {
        short: r####"저장소 등록"####,
        title: r####"apt 저장소 등록"####,
        time: r####"2분"####,
        description: r####"Docker 공식 GPG 키와 저장소를 등록합니다."####,
        why: r####"배포판 기본 저장소보다 최신·공식 패키지를 받기 위해서입니다."####,
        commands: &[
            r####"sudo apt update && sudo apt install -y ca-certificates curl"####,
            r####"sudo install -m 0755 -d /etc/apt/keyrings"####,
            r####"sudo curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o /etc/apt/keyrings/docker.asc"####,
            r####"# 이후 공식 문서의 echo "deb [signed-by=…] …" 저장소 등록 명령 실행"####,
        ],
        warning: Some(
            r####"공식 문서의 저장소 등록 명령은 버전에 따라 형식이 바뀝니다. 복사 전 확인하세요."####,
        ),
    },
    Step {
        short: r####"Engine 설치"####,
        title: r####"Docker Engine 설치"####,
        time: r####"2분"####,
        description: r####"엔진, CLI, containerd, buildx, compose 플러그인을 설치합니다."####,
        why: r####"docker 명령과 데몬이 포함된 패키지 묶음입니다."####,
        commands: &[
            r####"sudo apt update"####,
            r####"sudo apt install -y docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin"####,
        ],
        warning: None,
    },
    Step {
        short: r####"권한 설정"####,
        title: r####"일반 사용자 권한"####,
        time: r####"1분"####,
        description: r####"sudo 없이 docker를 쓰도록 docker 그룹에 추가합니다."####,
        why: r####"매번 sudo를 쓰지 않기 위해서입니다. (보안상 docker 그룹은 root 급 권한임에 유의)"####,
        commands: &[
            r####"sudo usermod -aG docker $USER"####,
            r####"newgrp docker"####,
        ],
        warning: None,
    },
    Step {
        short: r####"검증"####,
        title: r####"hello-world 실행"####,
        time: r####"1분"####,
        description: r####"이미지를 받아 실행되면 설치가 정상입니다."####,
        why: r####"데몬, 네트워크, 레지스트리 접근을 한 번에 검증합니다."####,
        commands: &[r####"docker run hello-world"####, r####"docker version"####],
        warning: None,
    },
];

pub const KUBERNETES_STEPS: &[Step] = &[
    Step {
        short: r####"사전 설정"####,
        title: r####"모든 노드 사전 설정"####,
        time: r####"5분"####,
        description: r####"swap을 끄고 커널 모듈·네트워크 파라미터를 설정합니다."####,
        why: r####"kubelet은 기본적으로 swap 켜진 노드에서 시작되지 않고, 컨테이너 네트워크는 브리지 필터링이 필요합니다."####,
        commands: &[
            r####"sudo swapoff -a && sudo sed -i "/ swap / s/^/#/" /etc/fstab"####,
            r####"sudo modprobe overlay && sudo modprobe br_netfilter"####,
            r####"# /etc/sysctl.d/k8s.conf: net.bridge.bridge-nf-call-iptables = 1, net.ipv4.ip_forward = 1"####,
            r####"sudo sysctl --system"####,
        ],
        warning: Some(r####"swap을 끄지 않으면 kubeadm이 preflight에서 실패합니다."####),
    },
    Step {
        short: r####"런타임"####,
        title: r####"컨테이너 런타임(containerd) 설치"####,
        time: r####"5분"####,
        description: r####"Pod의 컨테이너를 실제로 실행할 런타임을 설치합니다."####,
        why: r####"쿠버네티스는 컨테이너를 직접 돌리지 않고 CRI 런타임에 맡깁니다."####,
        commands: &[
            r####"sudo apt install -y containerd"####,
            r####"sudo mkdir -p /etc/containerd && containerd config default | sudo tee /etc/containerd/config.toml"####,
            r####"# SystemdCgroup = true 로 변경"####,
            r####"sudo systemctl restart containerd"####,
        ],
        warning: Some(r####"SystemdCgroup 설정을 빼먹으면 Pod가 반복 재시작합니다."####),
    },
    Step {
        short: r####"kubeadm 설치"####,
        title: r####"kubeadm · kubelet · kubectl 설치"####,
        time: r####"5분"####,
        description: r####"공식 pkgs.k8s.io 저장소를 등록하고 세 도구를 설치한 뒤 버전을 고정(hold)합니다."####,
        why: r####"자동 업그레이드로 클러스터 버전이 어긋나는 일을 방지합니다."####,
        commands: &[
            r####"# 공식 문서의 pkgs.k8s.io 저장소 등록 후"####,
            r####"sudo apt install -y kubelet kubeadm kubectl"####,
            r####"sudo apt-mark hold kubelet kubeadm kubectl"####,
        ],
        warning: None,
    },
    Step {
        short: r####"init"####,
        title: r####"컨트롤 플레인 초기화 (master)"####,
        time: r####"3분"####,
        description: r####"마스터 노드에서 클러스터를 만들고 kubectl 설정을 복사합니다."####,
        why: r####"API Server, etcd 등 컨트롤 플레인이 기동되는 순간입니다."####,
        commands: &[
            r####"sudo kubeadm init --pod-network-cidr=10.244.0.0/16"####,
            r####"mkdir -p $HOME/.kube"####,
            r####"sudo cp /etc/kubernetes/admin.conf $HOME/.kube/config"####,
            r####"sudo chown $(id -u):$(id -g) $HOME/.kube/config"####,
        ],
        warning: Some(r####"출력 마지막의 kubeadm join 명령을 반드시 복사해 두세요."####),
    },
    Step {
        short: r####"CNI"####,
        title: r####"Pod 네트워크(CNI) 설치"####,
        time: r####"2분"####,
        description: r####"Pod끼리 통신하게 해주는 네트워크 플러그인(예: Flannel)을 설치합니다."####,
        why: r####"CNI가 없으면 노드가 NotReady 상태로 남습니다."####,
        commands: &[
            r####"kubectl apply -f https://github.com/flannel-io/flannel/releases/latest/download/kube-flannel.yml"####,
            r####"kubectl get nodes"####,
        ],
        warning: None,
    },
    Step {
        short: r####"join"####,
        title: r####"워커 노드 합류"####,
        time: r####"2분"####,
        description: r####"각 워커에서 init 때 출력된 join 명령을 실행합니다."####,
        why: r####"워커가 컨트롤 플레인에 등록되어 스케줄 대상이 됩니다."####,
        commands: &[
            r####"sudo kubeadm join <MASTER_IP>:6443 --token <token> --discovery-token-ca-cert-hash sha256:<hash>"####,
            r####"kubectl get nodes   # master에서 확인"####,
        ],
        warning: None,
    },
    Step {
        short: r####"앱 배포"####,
        title: r####"첫 앱 배포"####,
        time: r####"2분"####,
        description: r####"Deployment로 nginx를 3개 띄우고 Service로 노출합니다."####,
        why: r####"클러스터가 실제로 일을 하는지 검증합니다."####,
        commands: &[
            r####"kubectl create deployment web --image=nginx --replicas=3"####,
            r####"kubectl expose deployment web --port=80 --type=NodePort"####,
            r####"kubectl get pods -o wide"####,
        ],
        warning: None,
    },
];
