//! 왼쪽 메뉴 정의. 솔루션 색상 구분용 `css` 값은 static/css/app.css 의 클래스 이름이다.

pub struct NavItem {
    pub path: &'static str,
    pub label: &'static str,
    pub css: &'static str,
}

pub struct NavGroup {
    pub title: &'static str,
    pub items: &'static [NavItem],
}

pub const NAV: &[NavGroup] = &[
    NavGroup {
        title: "시작",
        items: &[NavItem {
            path: "/",
            label: "개요",
            css: "",
        }],
    },
    NavGroup {
        title: "OPENSTACK",
        items: &[
            NavItem {
                path: "/openstack",
                label: "안내 · 정보",
                css: "os",
            },
            NavItem {
                path: "/openstack/build",
                label: "구축 가이드",
                css: "os sub",
            },
            NavItem {
                path: "/openstack/manage",
                label: "노드 · VM 관리 ★",
                css: "os sub",
            },
        ],
    },
    NavGroup {
        title: "DOCKER",
        items: &[
            NavItem {
                path: "/docker",
                label: "안내 · 정보",
                css: "dk",
            },
            NavItem {
                path: "/docker/build",
                label: "구축 가이드",
                css: "dk sub",
            },
            NavItem {
                path: "/docker/manage",
                label: "실습 · 관리",
                css: "dk sub",
            },
        ],
    },
    NavGroup {
        title: "KUBERNETES",
        items: &[
            NavItem {
                path: "/k8s",
                label: "안내 · 정보",
                css: "k8",
            },
            NavItem {
                path: "/k8s/build",
                label: "구축 가이드",
                css: "k8 sub",
            },
            NavItem {
                path: "/k8s/manage",
                label: "실습 · 관리",
                css: "k8 sub",
            },
        ],
    },
    NavGroup {
        title: "통합",
        items: &[NavItem {
            path: "/integrated",
            label: "통합 구축 콘솔 ★",
            css: "",
        }],
    },
];
