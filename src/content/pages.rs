//! 페이지 목록. URL 하나당 한 줄이며, 라우트 등록과 테스트가 이 표를 같이 쓴다.

/// 서버가 알고 있는 페이지 하나.
pub struct PageSpec {
    pub path: &'static str,
    pub title: &'static str,
}

pub const PAGES: &[PageSpec] = &[
    PageSpec {
        path: "/",
        title: "개요",
    },
    PageSpec {
        path: "/openstack",
        title: "OpenStack 안내",
    },
    PageSpec {
        path: "/openstack/build",
        title: "OpenStack 구축 가이드",
    },
    PageSpec {
        path: "/openstack/manage",
        title: "OpenStack 노드·VM 관리",
    },
    PageSpec {
        path: "/docker",
        title: "Docker 안내",
    },
    PageSpec {
        path: "/docker/build",
        title: "Docker 구축 가이드",
    },
    PageSpec {
        path: "/docker/manage",
        title: "Docker 이미지·컨테이너 운영",
    },
    PageSpec {
        path: "/k8s",
        title: "Kubernetes 안내",
    },
    PageSpec {
        path: "/k8s/build",
        title: "Kubernetes 구축 가이드",
    },
    PageSpec {
        path: "/k8s/manage",
        title: "Kubernetes 운영",
    },
    PageSpec {
        path: "/integrated",
        title: "통합 구축 콘솔",
    },
];

pub fn find(path: &str) -> Option<&'static PageSpec> {
    PAGES.iter().find(|page| page.path == path)
}
