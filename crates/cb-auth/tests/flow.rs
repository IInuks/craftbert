//! Full login flow against a wiremock server.

use std::time::Duration;

use cb_auth::{
    xerr, Account, AccountKind, AccountStore, AuthError, Authenticator, CancelToken, Endpoints, SkinVariant,
};
use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PROFILE_ID: &str = "069a79f444e94726a5befca90e38aaf5";

fn auth(server: &MockServer) -> Authenticator {
    Authenticator::with_endpoints(Some("test-client"), Endpoints::single(&server.uri())).unwrap()
}

fn device_code(interval: u64, expires_in: u64) -> serde_json::Value {
    json!({
        "device_code": "DEV123",
        "user_code": "ABCD-EFGH",
        "verification_uri": "https://www.microsoft.com/link",
        "expires_in": expires_in,
        "interval": interval,
        "message": "To sign in, use a web browser…"
    })
}

async fn mount_devicecode(server: &MockServer, interval: u64, expires_in: u64) {
    Mock::given(method("POST"))
        .and(path("/msa/devicecode"))
        .and(body_string_contains("client_id=test-client"))
        .and(body_string_contains("scope=XboxLive.signin+offline_access"))
        .respond_with(ResponseTemplate::new(200).set_body_json(device_code(interval, expires_in)))
        .mount(server)
        .await;
}

async fn mount_token_ok(server: &MockServer) {
    // First poll: pending, then success.
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .and(body_string_contains("device_code=DEV123"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "authorization_pending"})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .and(body_string_contains("device_code=DEV123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "MSA_AT", "refresh_token": "MSA_RT", "expires_in": 3600, "token_type": "Bearer"
        })))
        .with_priority(2)
        .mount(server)
        .await;
}

async fn mount_xbox(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/xbl/user/authenticate"))
        .and(body_string_contains("\"RpsTicket\":\"d=MSA_AT\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Token": "XBL_TOKEN", "DisplayClaims": {"xui": [{"uhs": "UHS1"}]}
        })))
        .mount(server)
        .await;
}

async fn mount_xsts_ok(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/xsts/xsts/authorize"))
        .and(body_string_contains("rp://api.minecraftservices.com/"))
        .and(body_string_contains("XBL_TOKEN"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Token": "XSTS_TOKEN", "DisplayClaims": {"xui": [{"uhs": "UHS1"}]}
        })))
        .mount(server)
        .await;
}

fn mc_jwt() -> String {
    use base64::Engine;
    let p = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"xuid":"2535400000000001"}"#);
    format!("eyJhbGciOiJIUzI1NiJ9.{p}.sig")
}

async fn mount_mc_login(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/mc/authentication/login_with_xbox"))
        .and(body_string_contains("XBL3.0 x=UHS1;XSTS_TOKEN"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "username": "some-guid", "access_token": mc_jwt(), "expires_in": 86400, "token_type": "Bearer"
        })))
        .mount(server)
        .await;
}

async fn mount_entitlements(server: &MockServer, owned: bool) {
    let items = if owned {
        json!([{"name": "product_minecraft", "signature": "x"}, {"name": "game_minecraft", "signature": "y"}])
    } else {
        json!([])
    };
    Mock::given(method("GET"))
        .and(path("/mc/entitlements/mcstore"))
        .and(header("authorization", format!("Bearer {}", mc_jwt()).as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"items": items, "signature": "s"})))
        .mount(server)
        .await;
}

fn profile_json() -> serde_json::Value {
    json!({
        "id": PROFILE_ID,
        "name": "Crafter",
        "skins": [{"id": "s1", "state": "ACTIVE", "url": "http://textures/skin1", "variant": "SLIM"}],
        "capes": [
            {"id": "c1", "state": "ACTIVE", "url": "http://textures/cape1", "alias": "Migrator"},
            {"id": "c2", "state": "INACTIVE", "url": "http://textures/cape2", "alias": "Vanilla"}
        ]
    })
}

async fn mount_profile(server: &MockServer, exists: bool) {
    let resp = if exists {
        ResponseTemplate::new(200).set_body_json(profile_json())
    } else {
        ResponseTemplate::new(404).set_body_json(json!({"error": "NOT_FOUND"}))
    };
    Mock::given(method("GET")).and(path("/mc/minecraft/profile")).respond_with(resp).mount(server).await;
}

async fn full_server() -> MockServer {
    let server = MockServer::start().await;
    mount_devicecode(&server, 0, 60).await;
    mount_token_ok(&server).await;
    mount_xbox(&server).await;
    mount_xsts_ok(&server).await;
    mount_mc_login(&server).await;
    mount_entitlements(&server, true).await;
    mount_profile(&server, true).await;
    server
}

#[tokio::test]
async fn success_path() {
    let server = full_server().await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    assert_eq!(code.user_code, "ABCD-EFGH");
    assert_eq!(code.verification_uri, "https://www.microsoft.com/link");
    assert_eq!(code.expires_in, 60);
    let acc = auth.poll_login(&code, &CancelToken::new()).await.unwrap();
    assert_eq!(acc.kind, AccountKind::Msa);
    assert_eq!(acc.id.simple().to_string(), PROFILE_ID);
    assert_eq!(acc.name, "Crafter");
    assert_eq!(acc.mc_token, mc_jwt());
    assert_eq!(acc.msa_refresh_token.as_deref(), Some("MSA_RT"));
    assert_eq!(acc.xuid.as_deref(), Some("2535400000000001"));
    assert_eq!(acc.skin_url.as_deref(), Some("http://textures/skin1"));
    assert_eq!(acc.skin_variant, SkinVariant::Slim);
    assert_eq!(acc.cape.as_ref().unwrap().alias, "Migrator");
    assert_eq!(acc.capes.len(), 2);
    assert!(!acc.is_expired());
    assert!(!acc.dev);
    let la = acc.launch_auth(Some("test-client"));
    assert_eq!(la.user_type, "msa");
    assert_eq!(la.uuid, PROFILE_ID);
}

#[tokio::test]
async fn no_client_id() {
    let e = Authenticator::new(None).unwrap_err();
    assert!(matches!(e, AuthError::NoClientId));
    assert!(e.user_message().contains("portal.azure.com"));
    assert!(matches!(Authenticator::new(Some("  ")).unwrap_err(), AuthError::NoClientId));
}

#[tokio::test]
async fn invalid_app_registration_on_devicecode() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/msa/devicecode"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "unauthorized_client",
            "error_description": "AADSTS700016: Application not found\r\nTrace ID: x"
        })))
        .mount(&server)
        .await;
    let e = auth(&server).start_login().await.unwrap_err();
    match &e {
        AuthError::AppRegistrationInvalid(d) => assert!(d.contains("AADSTS700016")),
        other => panic!("{other:?}"),
    }
    assert!(e.user_message().contains("Azure"));
}

async fn xsts_error(code: u64) -> AuthError {
    let server = MockServer::start().await;
    mount_devicecode(&server, 0, 60).await;
    mount_token_ok(&server).await;
    mount_xbox(&server).await;
    Mock::given(method("POST"))
        .and(path("/xsts/xsts/authorize"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "Identity": "0", "XErr": code, "Message": "", "Redirect": "https://start.ui.xboxlive.com/x"
        })))
        .mount(&server)
        .await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    auth.poll_login(&code, &CancelToken::new()).await.unwrap_err()
}

#[tokio::test]
async fn xsts_errors() {
    assert!(matches!(xsts_error(xerr::NO_XBOX_ACCOUNT).await, AuthError::NoXboxAccount));
    assert!(matches!(xsts_error(xerr::COUNTRY_BLOCKED).await, AuthError::XboxCountryBlocked));
    assert!(matches!(
        xsts_error(xerr::ADULT_VERIFICATION).await,
        AuthError::AdultVerificationRequired(2148916236)
    ));
    assert!(matches!(
        xsts_error(xerr::ADULT_VERIFICATION_2).await,
        AuthError::AdultVerificationRequired(2148916237)
    ));
    let e = xsts_error(xerr::CHILD_ACCOUNT).await;
    assert!(matches!(e, AuthError::ChildAccount));
    assert!(e.user_message().contains("Familie"));
    assert!(matches!(xsts_error(1234).await, AuthError::Xsts { code: 1234, .. }));
}

#[tokio::test]
async fn device_code_expired_by_server() {
    let server = MockServer::start().await;
    mount_devicecode(&server, 0, 60).await;
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "expired_token"})))
        .mount(&server)
        .await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    let e = auth.poll_login(&code, &CancelToken::new()).await.unwrap_err();
    assert!(matches!(e, AuthError::DeviceCodeExpired), "{e:?}");
}

#[tokio::test]
async fn device_code_expired_by_deadline() {
    let server = MockServer::start().await;
    mount_devicecode(&server, 1, 1).await;
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "authorization_pending"})))
        .mount(&server)
        .await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    let t = std::time::Instant::now();
    let e = auth.poll_login(&code, &CancelToken::new()).await.unwrap_err();
    assert!(matches!(e, AuthError::DeviceCodeExpired), "{e:?}");
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn login_declined() {
    let server = MockServer::start().await;
    mount_devicecode(&server, 0, 60).await;
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "authorization_declined"})))
        .mount(&server)
        .await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    assert!(matches!(
        auth.poll_login(&code, &CancelToken::new()).await.unwrap_err(),
        AuthError::LoginDeclined
    ));
}

#[tokio::test]
async fn cancel_while_polling() {
    let server = MockServer::start().await;
    mount_devicecode(&server, 30, 900).await;
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "authorization_pending"})))
        .mount(&server)
        .await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        c2.cancel();
    });
    let t = std::time::Instant::now();
    let e = auth.poll_login(&code, &cancel).await.unwrap_err();
    assert!(matches!(e, AuthError::Cancelled));
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn game_not_owned() {
    let server = MockServer::start().await;
    mount_devicecode(&server, 0, 60).await;
    mount_token_ok(&server).await;
    mount_xbox(&server).await;
    mount_xsts_ok(&server).await;
    mount_mc_login(&server).await;
    mount_entitlements(&server, false).await;
    mount_profile(&server, false).await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    let e = auth.poll_login(&code, &CancelToken::new()).await.unwrap_err();
    assert!(matches!(e, AuthError::GameNotOwned), "{e:?}");
    assert!(e.user_message().contains("Java Edition"));
}

#[tokio::test]
async fn owned_but_no_profile() {
    let server = MockServer::start().await;
    mount_devicecode(&server, 0, 60).await;
    mount_token_ok(&server).await;
    mount_xbox(&server).await;
    mount_xsts_ok(&server).await;
    mount_mc_login(&server).await;
    mount_entitlements(&server, true).await;
    mount_profile(&server, false).await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    let e = auth.poll_login(&code, &CancelToken::new()).await.unwrap_err();
    assert!(matches!(e, AuthError::NoProfile), "{e:?}");
}

#[tokio::test]
async fn app_not_approved_by_mojang() {
    let server = MockServer::start().await;
    mount_devicecode(&server, 0, 60).await;
    mount_token_ok(&server).await;
    mount_xbox(&server).await;
    mount_xsts_ok(&server).await;
    Mock::given(method("POST"))
        .and(path("/mc/authentication/login_with_xbox"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "path": "/authentication/login_with_xbox",
            "errorMessage": "Invalid app registration, see https://aka.ms/AppRegInfo for more information"
        })))
        .mount(&server)
        .await;
    let auth = auth(&server);
    let code = auth.start_login().await.unwrap();
    let e = auth.poll_login(&code, &CancelToken::new()).await.unwrap_err();
    assert!(matches!(e, AuthError::AppNotApproved(_)), "{e:?}");
    assert!(e.user_message().contains("Mojang"));
}

fn expired_account() -> Account {
    let mut a = Account::offline("Crafter").unwrap();
    a.id = uuid::Uuid::parse_str(PROFILE_ID).unwrap();
    a.kind = AccountKind::Msa;
    a.dev = false;
    a.mc_token = "OLD".into();
    a.mc_expires = 1;
    a.msa_refresh_token = Some("OLD_RT".into());
    a
}

async fn mount_refresh_ok(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=OLD_RT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "MSA_AT", "refresh_token": "NEW_RT", "expires_in": 3600
        })))
        .mount(server)
        .await;
}

#[tokio::test]
async fn refresh_flow() {
    let server = MockServer::start().await;
    mount_refresh_ok(&server).await;
    mount_xbox(&server).await;
    mount_xsts_ok(&server).await;
    mount_mc_login(&server).await;
    mount_entitlements(&server, true).await;
    mount_profile(&server, true).await;
    let auth = auth(&server);
    let fresh = auth.refresh(&expired_account()).await.unwrap();
    assert_eq!(fresh.mc_token, mc_jwt());
    assert_eq!(fresh.msa_refresh_token.as_deref(), Some("NEW_RT"));
    assert!(!fresh.is_expired());
}

#[tokio::test]
async fn ensure_fresh_refreshes_and_saves() {
    let server = MockServer::start().await;
    mount_refresh_ok(&server).await;
    mount_xbox(&server).await;
    mount_xsts_ok(&server).await;
    mount_mc_login(&server).await;
    mount_entitlements(&server, true).await;
    mount_profile(&server, true).await;
    let auth = auth(&server);

    let dir = tempfile::tempdir().unwrap();
    let mut store = AccountStore::load(dir.path()).unwrap();
    let off = Account::offline("DevGuy").unwrap();
    store.upsert(off.clone());
    store.upsert(expired_account());
    let id = expired_account().id;
    store.set_active(id).unwrap();
    store.save().unwrap();

    // Offline accounts are never refreshed (no HTTP).
    assert_eq!(store.ensure_fresh(&auth, off.id).await.unwrap(), off);

    let fresh = store.ensure_active_fresh(&auth).await.unwrap();
    assert_eq!(fresh.msa_refresh_token.as_deref(), Some("NEW_RT"));
    let reloaded = AccountStore::load(dir.path()).unwrap();
    assert_eq!(reloaded.active().unwrap().mc_token, mc_jwt());
    assert_eq!(reloaded.accounts().len(), 2);

    // Fresh now → no further request.
    let n = server.received_requests().await.unwrap().len();
    store.ensure_fresh(&auth, id).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), n);
}

#[tokio::test]
async fn refresh_token_invalid() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/msa/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_grant", "error_description": "AADSTS70000: expired"
        })))
        .mount(&server)
        .await;
    let e = auth(&server).refresh(&expired_account()).await.unwrap_err();
    assert!(matches!(e, AuthError::RefreshTokenInvalid(_)), "{e:?}");
    assert!(matches!(
        auth(&server).refresh(&Account::offline("Dev").unwrap()).await.unwrap_err(),
        AuthError::NotMsa
    ));
}

#[tokio::test]
async fn skin_and_cape() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mc/minecraft/profile/skins"))
        .and(header("authorization", "Bearer TOK"))
        .and(|r: &wiremock::Request| {
            let has = |n: &[u8]| r.body.windows(n.len()).any(|w| w == n);
            has(b"name=\"variant\"") && has(b"slim") && has(b"name=\"file\"") && has(b"IHDR")
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(profile_json()))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/mc/minecraft/profile/capes/active"))
        .and(body_string_contains("\"capeId\":\"c2\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(profile_json()))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/mc/minecraft/profile/capes/active"))
        .respond_with(ResponseTemplate::new(200).set_body_json(profile_json()))
        .mount(&server)
        .await;
    let auth = auth(&server);
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&[0; 20]);
    let p = auth.upload_skin("TOK", png, SkinVariant::Slim).await.unwrap();
    assert_eq!(p.name, "Crafter");
    assert!(matches!(
        auth.upload_skin("TOK", b"nope".to_vec(), SkinVariant::Classic).await.unwrap_err(),
        AuthError::InvalidSkin(_)
    ));
    auth.set_cape("TOK", Some("c2")).await.unwrap();
    let p = auth.set_cape("TOK", None).await.unwrap();
    let mut acc = expired_account();
    p.apply_to(&mut acc);
    assert_eq!(acc.capes.len(), 2);
}
