//! 모든 화면 경로가 200, 모르는 경로가 404인지 확인한다.

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use cloud_infra_center::{
    app::build_router_with, config::Config, content::pages::PAGES, infra::exec::Executor,
};
use http_body_util::BodyExt;
use std::sync::Arc;
use tower::ServiceExt;

fn test_config() -> Config {
    let mut config = Config::from_env();
    config.static_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("static");
    config
}

async fn get(path: &str) -> (StatusCode, String, axum::http::HeaderMap) {
    let response = build_router_with(
        &test_config(),
        Executor::Mock(Arc::new(|_, _| String::new())),
    )
    .oneshot(Request::get(path).body(Body::empty()).unwrap())
    .await
    .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        String::from_utf8_lossy(&bytes).into_owned(),
        headers,
    )
}

#[tokio::test]
async fn every_page_returns_200_with_its_own_path() {
    for page in PAGES {
        let (status, body, _) = get(page.path).await;
        assert_eq!(status, StatusCode::OK, "{}", page.path);
        assert!(
            body.contains(&format!("data-path=\"{}\"", page.path)),
            "{}",
            page.path
        );
    }
}

#[tokio::test]
async fn current_page_is_highlighted_in_the_menu() {
    let (_, body, _) = get("/openstack/manage").await;
    assert!(body.contains("os sub on\" href=\"/openstack/manage\""));
}

#[tokio::test]
async fn unknown_path_returns_404_page() {
    let (status, body, _) = get("/없는/경로").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("404"));
}

#[tokio::test]
async fn trailing_slash_redirects_to_canonical_path() {
    let (status, _, headers) = get("/docker/").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/docker");
}

#[tokio::test]
async fn static_files_are_served() {
    for path in [
        "/static/css/app.css",
        "/static/fonts/PretendardVariable.woff2",
        "/static/fonts/JetBrainsMono-latin.woff2",
    ] {
        let (status, _, _) = get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
    }
    let (status, _, _) = get("/static/없음.css").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// 요구사항: 페이지 본문은 서버가 렌더링하며 JS를 쓰지 않는다.
/// 예외는 통합 콘솔의 구성도 끌기용 same-origin 스크립트 하나뿐이다.
const ALLOWED_SCRIPT: &str = r#"<script src="/static/js/diagram.js" defer></script>"#;
#[tokio::test]
async fn pages_contain_no_script_and_no_external_resources() {
    for page in PAGES {
        let (_, body, _) = get(page.path).await;
        let body = body.replace(ALLOWED_SCRIPT, "");
        assert!(
            !body.contains("<script"),
            "{} 에 script 가 있습니다",
            page.path
        );
        assert!(
            !body.contains("onclick="),
            "{} 에 인라인 이벤트가 있습니다",
            page.path
        );
        // 폰트·CSS를 외부 CDN에서 받지 않는다 (링크 이동용 a href 는 제외)
        assert!(
            !body.contains("<link rel=\"stylesheet\" href=\"http"),
            "{}",
            page.path
        );
    }
}

#[tokio::test]
async fn build_guides_render_their_steps_on_the_server() {
    let (_, body, _) = get("/k8s/build").await;
    assert!(body.contains("kubeadm init"));
    assert!(body.contains("id=\"step-7\""));
    let (_, body, _) = get("/openstack/build").await;
    assert!(body.contains("kolla-ansible deploy"));
}

// ---- 통합 구축 콘솔 (가짜 실행기로 실제 인프라 없이 검증) ----

const CANNED_STATE: &str = r#"@@servers
[{"ID":"1","Name":"arba-vm1","Status":"ACTIVE","Networks":{"arba-net":["10.10.0.5","192.168.1.202"]},"Image Name":"arba-cirros","Flavor":"arba.tiny","Host":"node-a"}]
@@flavors
[{"Name":"arba.tiny","RAM":512,"Disk":1,"VCPUs":1}]
@@images
[{"Name":"arba-cirros","Status":"active"}]
@@fips
[{"Fixed IP Address":"10.10.0.5","Floating IP Address":"192.168.1.202"}]
@@hyper
[{"Hypervisor Hostname":"node-a","State":"up","Host IP":"192.168.1.102"}]
@@hv:node-a
{"vcpus":12,"vcpus_used":1,"memory_mb":14000,"memory_mb_used":1000}
"#;

/// 상태 조회 스크립트에는 CANNED_STATE 를, 그 밖의 스크립트는 받은 내용을 기록하고 빈 출력을 돌려준다.
fn console_app(executed: Arc<std::sync::Mutex<Vec<String>>>) -> axum::Router {
    let mock = move |_: &str, script: &str| {
        if script.contains("openstack server list --long") {
            CANNED_STATE.to_string()
        } else {
            executed.lock().unwrap().push(script.to_string());
            "ok".to_string()
        }
    };
    build_router_with(&test_config(), Executor::Mock(Arc::new(mock)))
}

async fn send(
    app: &axum::Router,
    request: Request<Body>,
) -> (StatusCode, String, axum::http::HeaderMap) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        String::from_utf8_lossy(&bytes).into_owned(),
        headers,
    )
}

fn post(path: &str, form: &str) -> Request<Body> {
    Request::post(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_string()))
        .unwrap()
}

async fn wait_for_state(app: &axum::Router) -> String {
    for _ in 0..50 {
        let (_, body, _) = send(
            app,
            Request::get("/integrated").body(Body::empty()).unwrap(),
        )
        .await;
        if body.contains("arba-vm1") {
            return body;
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    panic!("클라우드 상태가 화면에 나타나지 않았습니다");
}

#[tokio::test]
async fn console_draws_servers_from_cloud_state() {
    let app = console_app(Default::default());
    let body = wait_for_state(&app).await;
    assert!(
        body.contains("192.168.1.202"),
        "Floating IP 가 보여야 합니다"
    );
    assert!(body.contains("node-a"));
    assert!(!body.replace(ALLOWED_SCRIPT, "").contains("<script"));
    for edge in [
        "data-from=\"grp-vm\" data-to=\"vm-arba-vm1\"",
        "class=\"pkt\"",
    ] {
        assert!(body.contains(edge), "구성도에 {edge} 가 있어야 합니다");
    }
}

#[tokio::test]
async fn console_rejects_bad_input_without_running_anything() {
    let executed: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let app = console_app(executed.clone());
    wait_for_state(&app).await;
    for (path, form, notice) in [
        (
            "/integrated/os/create",
            "name=x%3Brm+-rf+%2F&flavor=arba.tiny&image=arba-cirros",
            "bad-name",
        ),
        (
            "/integrated/os/create",
            "name=ok&flavor=evil%3Bid&image=arba-cirros",
            "bad-choice",
        ),
        (
            "/integrated/os/create",
            "name=vm9&flavor=arba.tiny&image=nope",
            "bad-choice",
        ),
        ("/integrated/os/vm/arba-nope/delete", "", "unknown-vm"),
        ("/integrated/os/vm/arba-vm1/format-disk", "", "bad-action"),
    ] {
        let (status, _, headers) = send(&app, post(path, form)).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{path}");
        assert!(
            headers[header::LOCATION].to_str().unwrap().contains(notice),
            "{path} → {:?}",
            headers[header::LOCATION]
        );
    }
    assert!(
        executed.lock().unwrap().is_empty(),
        "검증에 실패한 요청은 아무 명령도 실행하면 안 됩니다"
    );
}

#[tokio::test]
async fn console_refuses_to_create_a_duplicate_name() {
    let executed: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let app = console_app(executed.clone());
    wait_for_state(&app).await;
    let (_, _, headers) = send(
        &app,
        post(
            "/integrated/os/create",
            "name=arba-vm1&flavor=arba.tiny&image=arba-cirros",
        ),
    )
    .await;
    assert!(
        headers[header::LOCATION]
            .to_str()
            .unwrap()
            .contains("exists")
    );
    assert!(executed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn console_runs_a_valid_create_request() {
    let executed: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let app = console_app(executed.clone());
    wait_for_state(&app).await;
    let (status, _, headers) = send(
        &app,
        post(
            "/integrated/os/create",
            "name=Web-2&flavor=arba.tiny&image=arba-cirros&floating=on",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(
        headers[header::LOCATION]
            .to_str()
            .unwrap()
            .contains("started")
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let scripts = executed.lock().unwrap();
    assert_eq!(scripts.len(), 1);
    assert!(
        scripts[0].contains("--wait web-2"),
        "이름은 입력한 그대로 쓰여야 합니다"
    );
    assert!(scripts[0].contains("floating ip create"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn creating_a_vm_shows_a_pulsing_placeholder_card_in_the_diagram() {
    let mock = |_: &str, script: &str| {
        if script.contains("openstack server list --long") {
            CANNED_STATE.to_string()
        } else {
            std::thread::sleep(std::time::Duration::from_millis(800)); // 작업이 도는 동안을 흉내 낸다
            "ok".to_string()
        }
    };
    let app = build_router_with(&test_config(), Executor::Mock(Arc::new(mock)));
    wait_for_state(&app).await;
    let (status, _, _) = send(
        &app,
        post(
            "/integrated/os/create",
            "name=ghost-1&flavor=arba.tiny&image=arba-cirros&floating=on",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_, page, _) = send(
        &app,
        Request::get("/integrated?tab=os")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(
        page.contains("id=\"n-vm-ghost-1\""),
        "만드는 중인 VM 자리표시 카드가 있어야 한다"
    );
    let ghost = page.split("id=\"n-vm-ghost-1\"").next().unwrap();
    let class_start = ghost.rfind("<g class=\"").unwrap();
    assert!(
        ghost[class_start..].contains(" working"),
        "자리표시 카드에 working(물결) 클래스가 붙어야 한다: {}",
        &ghost[class_start..]
    );
    assert!(page.contains("생성 중"));
}

#[tokio::test]
async fn cross_origin_writes_are_rejected() {
    let executed: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let app = console_app(executed.clone());
    wait_for_state(&app).await;
    let evil = Request::post("/integrated/os/vm/arba-vm1/delete")
        .header(header::HOST, "127.0.0.1:8080")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = send(&app, evil).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let same = Request::post("/integrated/os/vm/arba-vm1/stop")
        .header(header::HOST, "127.0.0.1:8080")
        .header(header::ORIGIN, "http://127.0.0.1:8080")
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = send(&app, same).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert_eq!(
        executed.lock().unwrap().len(),
        1,
        "허용된 요청 한 건만 실행돼야 합니다"
    );
}
