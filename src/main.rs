//! 서버 기동만 담당한다. 라우터 조립은 `app`, 설정은 `config`에 있다.

use cloud_infra_center::{app, config::Config};

#[tokio::main]
async fn main() {
    // RUST_LOG 가 없으면 info 수준으로 출력한다.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,tower_http=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let config = Config::from_env();
    let router = app::build_router(&config);

    let listener = tokio::net::TcpListener::bind(config.bind_address)
        .await
        .expect("지정한 주소에 바인딩하지 못했습니다");
    tracing::info!(
        "클라우드 인프라 구축 센터 시작: http://{}",
        config.bind_address
    );

    axum::serve(listener, router)
        .await
        .expect("서버 실행 중 오류");
}
