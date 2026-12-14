//! 클라우드 인프라 구축 센터 — OpenStack / Docker / Kubernetes 학습·구축 웹앱.
//!
//! 모듈 책임
//! - `config`  : 환경 변수에서 읽는 실행 설정
//! - `app`     : 라우터 조립(정적 파일·압축·로깅·404)
//! - `routes`  : URL 하나가 함수 하나. 솔루션별 파일로 분리
//! - `content` : 네비게이션·페이지·교육 콘텐츠 같은 "데이터" (코드와 분리)
//! - `views`   : Askama 템플릿에 넘기는 모델과 구성도 배치 계산
//! - `infra`   : 실제 인프라(SSH로 OpenStack 등)와 닿는 계층
//! - `state`   : 핸들러가 공유하는 상태
//! - `error`   : 공통 오류 응답 (404 등)

pub mod app;
pub mod config;
pub mod content;
pub mod error;
pub mod infra;
pub mod routes;
pub mod state;
pub mod views;
