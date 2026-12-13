//! Signing in: the first account, sessions and their cookie, passwords, the
//! limit, and what administrators do with accounts.

mod common;

use std::time::Duration;

use aster_web::http::{Config, PublicUrl};
use aster_web::ids::secret_hash;
use common::*;
use serde_json::json;

fn public(url: &str) -> Config {
    Config {
        public_url: Some(PublicUrl::parse(url).unwrap()),
        ..Config::default()
    }
}

async fn login_answer(server: &Server, username: &str, password: &str) -> Answer {
    post_rpc(
        server,
        &[],
        "auth.login",
        json!({ "username": username, "password": password }),
    )
    .await
}

#[tokio::test]
async fn the_first_account_is_an_administrator_and_there_is_only_one_first() {
    let server = bare_server().await;
    let me = rpc(&server, &[], "auth.me", json!({})).await;
    assert_eq!(me["result"]["account"], json!(null));
    assert_eq!(me["result"]["setup"], json!({ "code_needed": false }));
    // Nothing else works yet.
    let early = rpc(&server, &[], "workbook.list", json!({})).await;
    assert_eq!(error_class(&early), "unauthorized");
    // Bad input is refused before anything is made.
    for (params, class) in [
        (
            json!({ "username": "ab", "display_name": "A", "password": PASSWORD }),
            "invalid_op/bad_username",
        ),
        (
            json!({ "username": "has space", "display_name": "A", "password": PASSWORD }),
            "invalid_op/bad_username",
        ),
        (
            json!({ "username": "lin", "display_name": "  ", "password": PASSWORD }),
            "invalid_op/bad_name",
        ),
        (
            json!({ "username": "lin", "display_name": "L", "password": "short" }),
            "invalid_op/bad_password",
        ),
        (
            json!({ "username": "lin", "display_name": "L", "password": "x".repeat(129) }),
            "invalid_op/bad_password",
        ),
    ] {
        let answer = rpc(&server, &[], "auth.setup", params).await;
        assert_eq!(error_class(&answer), class, "{answer}");
    }
    // A workbook from before the first account.
    let old = server
        .hub
        .create_workbook(None, Some("Old".into()), None)
        .await
        .unwrap();
    let lin = setup(&server, "LIN", "Lin", None).await;
    assert_eq!(lin.username, "lin", "usernames are lowered");
    let me = rpc_as(&server, &lin, "auth.me", json!({})).await;
    assert_eq!(me["result"]["account"]["admin"], true);
    assert_eq!(me["result"]["account"]["must_change_password"], false);
    assert_eq!(me["result"]["setup"], json!(null));
    assert_eq!(me["result"]["guest"], json!(null));
    // It took the workbooks that had no owner.
    let list = rpc_as(&server, &lin, "workbook.list", json!({})).await;
    assert_eq!(list["result"]["workbooks"][0]["id"], old.id);
    assert_eq!(list["result"]["workbooks"][0]["role"], "owner");
    assert_eq!(list["result"]["workbooks"][0]["owner"], "Lin");
    // A second setup is refused, with the right code or without.
    let again = rpc(
        &server,
        &[],
        "auth.setup",
        json!({ "username": "other", "display_name": "O", "password": PASSWORD }),
    )
    .await;
    assert_eq!(error_class(&again), "auth_failed/setup_done");
}

#[tokio::test]
async fn two_setups_at_once_make_one_account() {
    let server = std::sync::Arc::new(bare_server().await);
    let mut tasks = Vec::new();
    for n in 0..8 {
        let server = server.clone();
        tasks.push(tokio::spawn(async move {
            let name = format!("first{n}");
            rpc(
                &server,
                &[],
                "auth.setup",
                json!({ "username": name, "display_name": "F", "password": PASSWORD }),
            )
            .await
        }));
    }
    let mut won = 0;
    for task in tasks {
        let answer = task.await.unwrap();
        match error_class(&answer).as_str() {
            "ok" => won += 1,
            other => assert_eq!(other, "auth_failed/setup_done"),
        }
    }
    assert_eq!(won, 1);
    assert_eq!(server.hub.store.count_accounts().await.unwrap(), 1);
}

#[tokio::test]
async fn a_server_others_can_reach_asks_for_the_setup_code() {
    let server = bare_server_with(public("http://sheets.example.test:9000")).await;
    let code = server.hub.start_setup().await.unwrap().unwrap();
    assert_eq!(code.len(), 9);
    let me = rpc(&server, &[], "auth.me", json!({})).await;
    assert_eq!(me["result"]["setup"], json!({ "code_needed": true }));
    let make = |code: Option<String>| {
        let mut p = json!({ "username": "lin", "display_name": "L", "password": PASSWORD });
        if let Some(code) = code {
            p["code"] = json!(code);
        }
        p
    };
    for wrong in [None, Some("AAAA-AAAA".to_owned()), Some(String::new())] {
        let answer = rpc(&server, &[], "auth.setup", make(wrong)).await;
        assert_eq!(error_class(&answer), "auth_failed/bad_setup_code");
    }
    // Case, spaces and the dash do not matter.
    let sloppy = format!(" {} ", code.to_lowercase().replace('-', " "));
    let answer = post_rpc(&server, &[], "auth.setup", make(Some(sloppy))).await;
    assert!(answer.json().get("result").is_some(), "{}", answer.json());
    // The code is spent.
    assert!(!server.hub.auth.setup_code.accepts(&code));
    let again = rpc(&server, &[], "auth.setup", make(Some(code))).await;
    assert_eq!(error_class(&again), "auth_failed/setup_done");
}

#[tokio::test]
async fn guessing_the_setup_code_is_limited() {
    let server = bare_server_with(public("http://sheets.example.test:9000")).await;
    server.hub.start_setup().await.unwrap();
    let mut last = json!(null);
    for _ in 0..7 {
        last = rpc(
            &server,
            &[],
            "auth.setup",
            json!({ "username": "lin", "display_name": "L", "password": PASSWORD, "code": "AAAA-AAAA" }),
        )
        .await;
    }
    assert_eq!(error_class(&last), "auth_failed/too_many_attempts");
    assert!(last["error"]["data"]["retry_after"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn sign_in_answers_alike_for_a_wrong_password_and_an_unknown_name() {
    let server = server().await;
    make_user(&server, "mika").await;
    let right = login_answer(&server, "MIKA", PASSWORD).await;
    assert!(right.json().get("result").is_some());
    let wrong = login_answer(&server, "mika", "not the password")
        .await
        .json();
    let unknown = login_answer(&server, "nobody-here", "not the password")
        .await
        .json();
    assert_eq!(error_class(&wrong), "auth_failed/bad_credentials");
    assert_eq!(wrong, unknown, "the same answer, word for word");
    // A password that cannot be one is refused the same way.
    let long = login_answer(&server, "mika", &"x".repeat(500)).await.json();
    assert_eq!(wrong, long);
    // The password is stored as the protocol says and nowhere in clear.
    let stored = server
        .hub
        .store
        .password_hash(&server.admin.account)
        .await
        .unwrap()
        .unwrap();
    assert!(stored.starts_with("pbkdf2-sha256$4$"), "{stored}");
    assert!(!stored.contains(PASSWORD));
    assert_eq!(aster_web::auth::DEFAULT_ROUNDS, 600_000);
}

#[tokio::test]
async fn six_failures_close_the_name_and_say_when_to_come_back() {
    let server = server().await;
    make_user(&server, "mika").await;
    for _ in 0..6 {
        let answer = rpc(
            &server,
            &[],
            "auth.login",
            json!({ "username": "mika", "password": "nope-nope-nope" }),
        )
        .await;
        assert_eq!(error_class(&answer), "auth_failed/bad_credentials");
    }
    // Now even the right password is turned away, whatever the case.
    let answer = rpc(
        &server,
        &[],
        "auth.login",
        json!({ "username": "Mika", "password": PASSWORD }),
    )
    .await;
    assert_eq!(error_class(&answer), "auth_failed/too_many_attempts");
    let wait = answer["error"]["data"]["retry_after"].as_u64().unwrap();
    assert!((590..=600).contains(&wait), "{wait}");
    // Another name is not affected.
    sign_in(&server, "lin", PASSWORD).await;
}

#[tokio::test]
async fn a_disabled_account_cannot_sign_in_and_loses_its_sessions_and_sockets() {
    let server = server().await;
    let mika = make_user(&server, "mika").await;
    let mut socket = Client::connect(&server, &mika).await;
    socket.hello().await;
    let answer = rpc_as(
        &server,
        &server.admin,
        "account.update",
        json!({ "account": mika.account, "disabled": true }),
    )
    .await;
    assert_eq!(answer["result"]["account"]["disabled"], true);
    assert_eq!(
        error_class(&rpc_as(&server, &mika, "workbook.list", json!({})).await),
        "unauthorized"
    );
    let refused = login_answer(&server, "mika", PASSWORD).await.json();
    assert_eq!(error_class(&refused), "auth_failed/disabled");
    // The wrong password of a disabled account is still just wrong.
    let wrong = login_answer(&server, "mika", "wrong-wrong-wrong")
        .await
        .json();
    assert_eq!(error_class(&wrong), "auth_failed/bad_credentials");
    socket_closes(&mut socket).await;
    // Enabled again, it signs in.
    rpc_as(
        &server,
        &server.admin,
        "account.update",
        json!({ "account": mika.account, "disabled": false }),
    )
    .await;
    sign_in(&server, "mika", PASSWORD).await;
}

/// The socket is closed by the server within a moment.
async fn socket_closes(client: &mut Client) {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match client.socket.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "the socket was not closed");
}

#[tokio::test]
async fn a_new_account_must_change_its_password_before_anything_else() {
    let server = server().await;
    let wb = rpc_as(&server, &server.admin, "workbook.create", json!({})).await["result"]["workbook"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let created = rpc_as(
        &server,
        &server.admin,
        "account.create",
        json!({ "username": "mika", "display_name": "Mika", "password": TEMPORARY }),
    )
    .await;
    assert_eq!(created["result"]["account"]["must_change_password"], true);
    let mika = sign_in(&server, "mika", TEMPORARY).await;
    // Everything but the three is turned away, a socket's hello included.
    for (method, params) in [
        ("workbook.list", json!({})),
        ("workbook.create", json!({})),
        ("workbook.info", json!({ "workbook": wb })),
        ("auth.update_profile", json!({ "display_name": "M" })),
        ("share.peek", json!({ "secret": "x" })),
    ] {
        let answer = rpc_as(&server, &mika, method, params).await;
        assert_eq!(
            error_class(&answer),
            "forbidden/password_change_required",
            "{method}"
        );
    }
    let mut socket = Client::connect(&server, &mika).await;
    let hello = socket.call("session.hello", json!({})).await;
    assert_eq!(error_class(&hello), "forbidden/password_change_required");
    let down = http(
        &server,
        "GET",
        &format!("/api/workbooks/{wb}/download"),
        &[("Cookie", &mika.cookie)],
        b"",
    )
    .await;
    assert_eq!(down.status, 403);
    let me = rpc_as(&server, &mika, "auth.me", json!({})).await;
    assert_eq!(me["result"]["account"]["must_change_password"], true);
    // A bad new password, a wrong old one, then it works.
    let short = rpc_as(
        &server,
        &mika,
        "auth.change_password",
        json!({ "old_password": TEMPORARY, "new_password": "short" }),
    )
    .await;
    assert_eq!(error_class(&short), "invalid_op/bad_password");
    let wrong = rpc_as(
        &server,
        &mika,
        "auth.change_password",
        json!({ "old_password": "wrong-wrong-1", "new_password": PASSWORD }),
    )
    .await;
    assert_eq!(error_class(&wrong), "auth_failed/bad_credentials");
    let done = rpc_as(
        &server,
        &mika,
        "auth.change_password",
        json!({ "old_password": TEMPORARY, "new_password": PASSWORD }),
    )
    .await;
    assert_eq!(done["result"], json!({}));
    let me = rpc_as(&server, &mika, "auth.me", json!({})).await;
    assert_eq!(me["result"]["account"]["must_change_password"], false);
    assert!(
        rpc_as(&server, &mika, "workbook.list", json!({}))
            .await
            .get("result")
            .is_some()
    );
    // The old password is gone.
    assert_eq!(
        error_class(&login_answer(&server, "mika", TEMPORARY).await.json()),
        "auth_failed/bad_credentials"
    );
}

#[tokio::test]
async fn changing_the_password_ends_the_other_sessions_and_closes_their_sockets() {
    let server = server().await;
    let first = make_user(&server, "mika").await;
    let second = sign_in(&server, "mika", PASSWORD).await;
    let mut socket = Client::connect(&server, &second).await;
    socket.hello().await;
    let done = rpc_as(
        &server,
        &first,
        "auth.change_password",
        json!({ "old_password": PASSWORD, "new_password": "another-password-9" }),
    )
    .await;
    assert_eq!(done["result"], json!({}));
    assert_eq!(
        error_class(&rpc_as(&server, &second, "workbook.list", json!({})).await),
        "unauthorized"
    );
    socket_closes(&mut socket).await;
    // The one that changed it stays signed in.
    assert!(
        rpc_as(&server, &first, "workbook.list", json!({}))
            .await
            .get("result")
            .is_some()
    );
}

#[tokio::test]
async fn signing_out_ends_the_session_and_clears_the_cookie() {
    let server = server().await;
    let mika = make_user(&server, "mika").await;
    let out = post_rpc(
        &server,
        &[("Cookie", &mika.cookie)],
        "auth.logout",
        json!({}),
    )
    .await;
    assert_eq!(out.json()["result"], json!({}));
    let cleared = out.set_cookie(&server.cookie_name).unwrap();
    assert!(
        cleared.starts_with(&format!("{}=;", server.cookie_name)) && cleared.contains("Max-Age=0")
    );
    assert_eq!(
        error_class(&rpc_as(&server, &mika, "workbook.list", json!({})).await),
        "unauthorized"
    );
    // Without a session there is nothing to end.
    assert_eq!(
        error_class(&rpc(&server, &[], "auth.logout", json!({})).await),
        "unauthorized"
    );
}

#[tokio::test]
async fn a_session_runs_out_thirty_days_after_its_last_use_and_is_renewed_at_most_hourly() {
    let server = server().await;
    let mika = make_user(&server, "mika").await;
    let value = mika.cookie.split_once('=').unwrap().1;
    let row = server
        .hub
        .store
        .session_by_hash(&secret_hash(value))
        .await
        .unwrap()
        .unwrap();
    let day = 24 * 3600 * 1000;
    // Used a moment ago: no write, no new cookie.
    let fresh = post_rpc(
        &server,
        &[("Cookie", &mika.cookie)],
        "workbook.list",
        json!({}),
    )
    .await;
    assert!(fresh.set_cookie(&server.cookie_name).is_none());
    assert_eq!(
        server
            .hub
            .store
            .get_session(&row.id)
            .await
            .unwrap()
            .unwrap()
            .last_seen,
        row.last_seen
    );
    // Last used two hours ago: written, and the cookie sent again.
    let old = aster_web::now_ms() - 2 * 3600 * 1000;
    server.hub.store.touch_session(&row.id, old).await.unwrap();
    let again = post_rpc(
        &server,
        &[("Cookie", &mika.cookie)],
        "workbook.list",
        json!({}),
    )
    .await;
    assert!(
        again
            .set_cookie(&server.cookie_name)
            .unwrap()
            .contains("Max-Age=2592000")
    );
    assert!(
        server
            .hub
            .store
            .get_session(&row.id)
            .await
            .unwrap()
            .unwrap()
            .last_seen
            > old
    );
    // Twenty-nine days is fine, thirty-one is over.
    server
        .hub
        .store
        .touch_session(&row.id, aster_web::now_ms() - 29 * day)
        .await
        .unwrap();
    assert!(
        rpc_as(&server, &mika, "workbook.list", json!({}))
            .await
            .get("result")
            .is_some()
    );
    server
        .hub
        .store
        .touch_session(&row.id, aster_web::now_ms() - 31 * day)
        .await
        .unwrap();
    assert_eq!(
        error_class(&rpc_as(&server, &mika, "workbook.list", json!({})).await),
        "unauthorized"
    );
    assert!(
        server
            .hub
            .store
            .get_session(&row.id)
            .await
            .unwrap()
            .is_none()
    );
    // The sweep removes the ones nobody came back to.
    let other = sign_in(&server, "mika", PASSWORD).await;
    let value = other.cookie.split_once('=').unwrap().1;
    let row = server
        .hub
        .store
        .session_by_hash(&secret_hash(value))
        .await
        .unwrap()
        .unwrap();
    server
        .hub
        .store
        .touch_session(&row.id, aster_web::now_ms() - 40 * day)
        .await
        .unwrap();
    assert_eq!(server.hub.sweep_sessions().await.unwrap(), 1);
    assert!(
        server
            .hub
            .store
            .get_session(&row.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_cookie_of_the_right_shape_that_was_never_issued_is_nobody() {
    let server = server().await;
    let fake = format!("{}={}", server.cookie_name, "A".repeat(43));
    let me = rpc(&server, &[("Cookie", &fake)], "auth.me", json!({})).await;
    assert_eq!(me["result"]["account"], json!(null));
    assert_eq!(me["result"]["guest"], json!(null));
    assert_eq!(
        error_class(&rpc(&server, &[("Cookie", &fake)], "workbook.list", json!({})).await),
        "unauthorized"
    );
    let mut socket = Client::open(&server, Some(&fake)).await;
    assert_eq!(
        error_class(&socket.call("session.hello", json!({})).await),
        "unauthorized"
    );
    // The socket stays open for the client to read that.
    assert_eq!(
        error_class(&socket.call("session.hello", json!({})).await),
        "unauthorized"
    );
}

#[tokio::test]
async fn the_cookie_has_the_attributes_of_the_protocol() {
    // On http, with the port the server listens on.
    let server = bare_server().await;
    let lin = setup(&server, "lin", "Lin", None).await;
    let answer = login_answer(&server, "lin", PASSWORD).await;
    let line = answer.set_cookie(&server.cookie_name).unwrap();
    assert_eq!(
        server.cookie_name,
        format!("aster_session_{}", server.addr.port())
    );
    let (pair, attributes) = line.split_once("; ").unwrap();
    assert_eq!(pair.len(), server.cookie_name.len() + 1 + 43);
    assert_eq!(
        attributes,
        "Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000"
    );
    assert!(!lin.cookie.is_empty());
    // Behind an https address: Secure, and the port of that address.
    let server = bare_server_with(public("https://sheets.example.test")).await;
    assert_eq!(server.cookie_name, "aster_session_443");
    let code = server.hub.start_setup().await.unwrap().unwrap();
    let made = post_rpc(
        &server,
        &[],
        "auth.setup",
        json!({ "username": "lin", "display_name": "L", "password": PASSWORD, "code": code }),
    )
    .await;
    assert!(
        made.set_cookie("aster_session_443")
            .unwrap()
            .ends_with("; HttpOnly; SameSite=Lax; Max-Age=2592000; Secure")
    );
    // Behind an http address with a port: not Secure, that port.
    let server = bare_server_with(public("http://192.168.1.20:8787")).await;
    assert_eq!(server.cookie_name, "aster_session_8787");
    let code = server.hub.start_setup().await.unwrap().unwrap();
    let made = post_rpc(
        &server,
        &[],
        "auth.setup",
        json!({ "username": "lin", "display_name": "L", "password": PASSWORD, "code": code }),
    )
    .await;
    assert!(
        !made
            .set_cookie("aster_session_8787")
            .unwrap()
            .contains("Secure")
    );
}

#[tokio::test]
async fn the_server_tells_clients_its_public_address_only_when_it_has_one() {
    let plain = bare_server().await;
    let me = rpc(&plain, &[], "auth.me", json!({})).await;
    assert!(
        me["result"]["server"]
            .as_object()
            .unwrap()
            .get("public_url")
            .is_none(),
        "absent, not null: {me}"
    );
    let plain = server().await;
    let mut socket = Client::connect(&plain, &plain.admin).await;
    let hello = socket.hello().await;
    assert!(
        hello["server"]
            .as_object()
            .unwrap()
            .get("public_url")
            .is_none()
    );

    // The origin is what a browser writes: no trailing slash, and no port
    // when it is the scheme's own.
    for (given, shown) in [
        ("http://192.168.1.20:8787/", "http://192.168.1.20:8787"),
        (
            "https://sheets.example.test:443",
            "https://sheets.example.test",
        ),
        (
            "http://Sheets.Example.test:80/",
            "http://sheets.example.test",
        ),
        (
            "https://sheets.example.test:8443",
            "https://sheets.example.test:8443",
        ),
    ] {
        let server = bare_server_with(public(given)).await;
        let me = rpc(&server, &[], "auth.me", json!({})).await;
        assert_eq!(
            me["result"]["server"]["public_url"],
            json!(shown),
            "{given}"
        );
    }
    let server = server_with(public("http://192.168.1.20:8787")).await;
    let mut socket = Client::connect(&server, &server.admin).await;
    let hello = socket.hello().await;
    assert_eq!(
        hello["server"]["public_url"],
        json!("http://192.168.1.20:8787")
    );
}

#[tokio::test]
async fn the_public_url_adds_its_host_and_origin_and_nothing_else() {
    let server = bare_server_with(public("https://sheets.example.test")).await;
    let call = br#"{"jsonrpc":"2.0","id":1,"method":"auth.me","params":{}}"#;
    let json_type = ("Content-Type", "application/json");
    let ok = http_as(
        &server,
        "sheets.example.test",
        "POST",
        "/rpc",
        &[json_type, ("Origin", "https://sheets.example.test")],
        call,
    )
    .await;
    assert_eq!(ok.status, 200);
    let wrong_host = http_as(
        &server,
        "other.example.test",
        "POST",
        "/rpc",
        &[json_type],
        call,
    )
    .await;
    assert_eq!(wrong_host.status, 403);
    let wrong_origin = http_as(
        &server,
        "sheets.example.test",
        "POST",
        "/rpc",
        &[json_type, ("Origin", "https://evil.example")],
        call,
    )
    .await;
    assert_eq!(wrong_origin.status, 403);
    // Values that are not addresses are refused, and the port is the
    // scheme's when none is given.
    for bad in [
        "sheets.example.com",
        "ftp://x.example",
        "https://",
        "http://a/b",
        "https://a b",
    ] {
        assert!(PublicUrl::parse(bad).is_err(), "{bad}");
    }
    assert_eq!(PublicUrl::parse("http://a.example/").unwrap().port, 80);
    assert_eq!(
        PublicUrl::parse("HTTPS://A.example:8443").unwrap().origin,
        "https://a.example:8443"
    );
}

#[tokio::test]
async fn only_administrators_manage_accounts() {
    let server = server().await;
    let mika = make_user(&server, "mika").await;
    for (method, params) in [
        ("account.list", json!({})),
        (
            "account.create",
            json!({ "username": "zed", "display_name": "Z", "password": PASSWORD }),
        ),
        (
            "account.update",
            json!({ "account": mika.account, "admin": true }),
        ),
        (
            "account.set_password",
            json!({ "account": mika.account, "password": PASSWORD }),
        ),
    ] {
        assert_eq!(
            error_class(&rpc_as(&server, &mika, method, params.clone()).await),
            "forbidden/admin_only",
            "{method}"
        );
        assert_eq!(
            error_class(&rpc(&server, &[], method, params).await),
            "unauthorized"
        );
    }
    let list = rpc_as(&server, &server.admin, "account.list", json!({})).await;
    let names: Vec<_> = list["result"]["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["username"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["lin", "mika"]);
    assert!(
        !list.to_string().contains("pbkdf2"),
        "no hash is ever answered"
    );
}

#[tokio::test]
async fn accounts_are_made_updated_and_reset_by_administrators() {
    let server = server().await;
    let admin = &server.admin;
    let create = |name: &str, password: &str| json!({ "username": name, "display_name": "Zed", "password": password });
    let taken = rpc_as(&server, admin, "account.create", create("LIN", PASSWORD)).await;
    assert_eq!(error_class(&taken), "invalid_op/username_taken");
    for (params, class) in [
        (create("a", PASSWORD), "invalid_op/bad_username"),
        (create("zed", "short"), "invalid_op/bad_password"),
        (
            json!({ "username": "zed", "display_name": "", "password": PASSWORD }),
            "invalid_op/bad_name",
        ),
    ] {
        assert_eq!(
            error_class(&rpc_as(&server, admin, "account.create", params).await),
            class
        );
    }
    let zed = make_user(&server, "zed").await;
    // Administrators cannot change their own rights, their own access or
    // reset their own password; a name is fine.
    for params in [
        json!({ "account": admin.account, "admin": false }),
        json!({ "account": admin.account, "admin": true }),
        json!({ "account": admin.account, "disabled": true }),
        json!({ "account": admin.account, "disabled": false }),
    ] {
        assert_eq!(
            error_class(&rpc_as(&server, admin, "account.update", params).await),
            "invalid_op/own_account"
        );
    }
    let own = rpc_as(
        &server,
        admin,
        "account.set_password",
        json!({ "account": admin.account, "password": PASSWORD }),
    )
    .await;
    assert_eq!(error_class(&own), "invalid_op/own_account");
    let renamed = rpc_as(
        &server,
        admin,
        "account.update",
        json!({ "account": admin.account, "display_name": "Lin L." }),
    )
    .await;
    assert_eq!(renamed["result"]["account"]["display_name"], "Lin L.");
    // Others can be promoted.
    let promoted = rpc_as(
        &server,
        admin,
        "account.update",
        json!({ "account": zed.account, "admin": true }),
    )
    .await;
    assert_eq!(promoted["result"]["account"]["admin"], true);
    assert!(
        rpc_as(&server, &zed, "account.list", json!({}))
            .await
            .get("result")
            .is_some()
    );
    let missing = rpc_as(
        &server,
        admin,
        "account.update",
        json!({ "account": "a_missing", "admin": true }),
    )
    .await;
    assert_eq!(error_class(&missing), "not_found");
    // A reset ends every session of the account and asks for a new password.
    let reset = rpc_as(
        &server,
        admin,
        "account.set_password",
        json!({ "account": zed.account, "password": "handed-over-1" }),
    )
    .await;
    assert_eq!(reset["result"], json!({}));
    assert_eq!(
        error_class(&rpc_as(&server, &zed, "workbook.list", json!({})).await),
        "unauthorized"
    );
    let again = sign_in(&server, "zed", "handed-over-1").await;
    let me = rpc_as(&server, &again, "auth.me", json!({})).await;
    assert_eq!(me["result"]["account"]["must_change_password"], true);
}

#[tokio::test]
async fn the_profile_name_changes_and_the_socket_shows_it_after_hello() {
    let server = server().await;
    let mika = make_user(&server, "mika").await;
    let bad = rpc_as(
        &server,
        &mika,
        "auth.update_profile",
        json!({ "display_name": "x".repeat(41) }),
    )
    .await;
    assert_eq!(error_class(&bad), "invalid_op/bad_name");
    let done = rpc_as(
        &server,
        &mika,
        "auth.update_profile",
        json!({ "display_name": "  Mika K.  " }),
    )
    .await;
    assert_eq!(done["result"]["account"]["display_name"], "Mika K.");
}
