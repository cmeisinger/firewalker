//! Runs the real server and talks to it as phones would.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use firewalker::backup::Kept;
use firewalker::calm::Calm;
use firewalker::connections::Limits;
use firewalker::device::{Device, Gear, Move, Paths, PresetEntry, Result, State};
use firewalker::files::Incoming;
use firewalker::firmware::Newest;
use firewalker::ideas::Ideas;
use firewalker::keeping::Home;
use firewalker::releases::{Places, Releases};
use firewalker::remote::{Remote, Sounds};
use firewalker::s3::Access;
use firewalker::tracks::Tracks;
use firewalker::tuner::Tuner;
use firewalker::wifi::Wifi;
use firewalker::{
    engine::Engine, favorites::Favorites, passcode::Passcode, sim::SimulatedPedal, web,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

struct Phone(WebSocketStream<MaybeTlsStream<TcpStream>>);

async fn server() -> SocketAddr {
    server_with(None).await
}

/// These tests connect without saying where from, so to the server they are
/// another device.
async fn server_with(passcode: Option<Passcode>) -> SocketAddr {
    serve(SimulatedPedal::new(), None, passcode).await
}

/// One that has the practice set's lists of gear.
async fn server_with_gear() -> SocketAddr {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let pedal = SimulatedPedal::with_models(models.clone());
    serve(pedal, Some(models), None).await
}

async fn serve(
    pedal: SimulatedPedal,
    models: Option<Arc<firewalker::models::Models>>,
    passcode: Option<Passcode>,
) -> SocketAddr {
    serve_with(pedal, models, None, passcode).await
}

async fn serve_with(
    pedal: SimulatedPedal,
    models: Option<Arc<firewalker::models::Models>>,
    library: Option<firewalker::backup::Library>,
    passcode: Option<Passcode>,
) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(pedal)),
        Favorites::load(None),
        models,
        library,
        no_website(),
        no_storage(),
        passcode,
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

impl Phone {
    /// Connect, and read the preset list and state every phone starts with.
    async fn join(address: SocketAddr) -> (Phone, Value) {
        let (socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/live"))
            .await
            .unwrap();
        let mut phone = Phone(socket);
        let presets = phone.next("presets").await;
        assert_eq!(presets["presets"].as_array().unwrap().len(), 128);
        let state = phone.next("state").await;
        (phone, state)
    }

    async fn send(&mut self, command: Value) {
        self.0
            .send(Message::Text(command.to_string().into()))
            .await
            .unwrap();
    }

    async fn next(&mut self, kind: &str) -> Value {
        self.until(|m| m["type"] == kind).await
    }

    async fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        self.until_within(5, wanted).await
    }

    async fn until_within(&mut self, seconds: u64, wanted: impl Fn(&Value) -> bool) -> Value {
        let search = async {
            while let Some(Ok(message)) = self.0.next().await {
                if let Message::Text(text) = message {
                    let value: Value = serde_json::from_str(&text).unwrap();
                    if wanted(&value) {
                        return value;
                    }
                }
            }
            panic!("the server hung up");
        };
        tokio::time::timeout(Duration::from_secs(seconds), search)
            .await
            .expect("nothing matching arrived")
    }
}

#[tokio::test]
async fn a_change_is_taken_back_from_another_phone() {
    let address = server().await;
    let (mut one, state) = Phone::join(address).await;
    let (mut two, _) = Phone::join(address).await;
    assert!(state["can_undo"] == false && state["can_redo"] == false);
    let is_state = |m: &Value| m["type"] == "state";
    one.send(json!({"type": "set_tempo", "epoch": state["epoch"], "bpm": 99.0}))
        .await;
    let seen = two.until(|m| is_state(m) && m["can_undo"] == true).await;
    two.send(json!({"type": "undo", "epoch": seen["epoch"]}))
        .await;
    let seen = one.until(|m| is_state(m) && m["can_redo"] == true).await;
    assert!(seen["tempo"] == state["tempo"] && seen["edited"] == false);
    one.send(json!({"type": "redo", "epoch": seen["epoch"]}))
        .await;
    one.until(|m| is_state(m) && m["tempo"] == 99.0 && m["edited"] == true)
        .await;
}

#[tokio::test]
async fn both_versions_can_be_heard_from_a_phone() {
    let address = server().await;
    let (mut phone, state) = Phone::join(address).await;
    let is_state = |m: &Value| m["type"] == "state";
    phone
        .send(json!({"type": "set_tempo", "epoch": state["epoch"], "bpm": 99.0}))
        .await;
    let seen = phone.until(|m| is_state(m) && m["tempo"] == 99.0).await;
    phone
        .send(json!({"type": "compare", "epoch": seen["epoch"], "saved": true}))
        .await;
    let seen = phone.until(|m| is_state(m) && m["comparing"] == true).await;
    assert!(seen["tempo"] == state["tempo"] && seen["edited"] == true);
    phone
        .send(json!({"type": "compare", "epoch": seen["epoch"], "saved": false}))
        .await;
    phone
        .until(|m| is_state(m) && m["comparing"] == false && m["tempo"] == 99.0)
        .await;
}

#[tokio::test]
async fn a_star_reaches_every_phone() {
    let address = server().await;
    let (mut one, state) = Phone::join(address).await;
    let (mut two, _) = Phone::join(address).await;
    one.send(json!({"type": "set_favorite", "index": 5, "starred": true}))
        .await;
    let starred = |m: &Value| m["type"] == "favorites" && m["presets"] == json!([5]);
    two.until(starred).await;
    // One that connects later has it from the start, and the pedal is left alone.
    let (socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/live"))
        .await
        .unwrap();
    let mut three = Phone(socket);
    three.until(starred).await;
    assert_eq!(three.next("state").await, state);
}

#[tokio::test]
async fn a_fast_knob_ends_where_it_was_left() {
    let (mut phone, state) = Phone::join(server().await).await;
    for step in 0..=100 {
        let value = step as f32 / 10.0;
        phone
            .send(json!({"type": "set_param", "epoch": state["epoch"], "block": 0, "param": 0, "value": value}))
            .await;
    }
    phone
        .until(|m| m["type"] == "state" && m["blocks"][0]["params"][0]["value"] == 10.0)
        .await;
}

#[tokio::test]
async fn mistakes_are_explained_and_the_connection_survives() {
    let (mut phone, state) = Phone::join(server().await).await;
    phone
        .0
        .send(Message::Text("nonsense".into()))
        .await
        .unwrap();
    phone.next("error").await;
    phone
        .send(json!({"type": "set_param", "epoch": state["epoch"], "block": 0, "param": 0, "value": 99}))
        .await;
    phone.next("error").await;
    phone
        .send(json!({"type": "set_enabled", "epoch": 0, "block": 0, "enabled": false}))
        .await;
    let stale = phone.next("error").await;
    let stale = stale["message"].as_str().unwrap();
    assert!(stale.contains("preset changed before that edit"), "{stale}");
    phone
        .send(json!({"type": "select_preset", "index": 2}))
        .await;
    phone
        .until(|m| m["type"] == "state" && m["preset"] == 2)
        .await;
}

#[tokio::test]
async fn a_phone_can_number_its_commands() {
    let address = server().await;
    let (mut phone, state) = Phone::join(address).await;
    let (mut other, _) = Phone::join(address).await;
    let epoch = &state["epoch"];
    let preset = json!({ "type": "select_preset", "index": 2 });
    let fine = [
        json!({ "type": "set_enabled", "epoch": epoch, "block": 0, "enabled": false }),
        json!({ "type": "set_favorite", "index": 3, "starred": true }),
        json!({ "type": "set_note", "index": 3, "note": "Loud" }),
        json!({ "type": "add_setlist", "name": "Friday" }),
    ];
    let wrong = [
        json!({ "type": "set_enabled", "epoch": 0, "block": 0, "enabled": false }),
        json!({ "type": "no_such_thing" }),
        json!({ "type": "set_favorite", "index": 200, "starred": true }),
        preset.clone(), // there are unsaved changes
    ];
    let all = (fine.iter().map(|c| (c, "accepted"))).chain(wrong.iter().map(|c| (c, "error")));
    for (number, (command, kind)) in (1..).zip(all) {
        let mut command = command.clone();
        command["request"] = number.into();
        phone.send(command.clone()).await;
        let answer = phone.until(|m| m["request"] == number).await;
        assert_eq!(answer["type"], kind, "{command}: {answer}");
        assert_eq!(answer["message"].is_string(), kind == "error", "{answer}");
    }

    // A phone that gives no numbers hears of mistakes only, and nobody hears the answers of others.
    phone.send(preset).await;
    assert_eq!(phone.next("error").await.get("request"), None);
    phone.send(json!({ "type": "undo", "epoch": epoch })).await;
    other.send(json!({ "type": "undo", "epoch": 0 })).await;
    other
        .until(|m| m["type"] == "error" && m.get("request").is_none())
        .await;
    phone
        .send(json!({ "type": "undo", "epoch": 0, "request": 99 }))
        .await;
    let last = phone
        .until(|m| m["type"] == "accepted" || m["type"] == "error")
        .await;
    assert_eq!(last["request"], 99);
}

#[tokio::test]
async fn a_fast_knob_gets_an_answer_to_each_command() {
    let (mut phone, state) = Phone::join(server().await).await;
    for number in 0..20 {
        phone
            .send(
                json!({ "type": "set_param", "epoch": state["epoch"], "block": 0, "param": 0,
                "value": number as f32 / 40.0, "request": number }),
            )
            .await;
    }
    // They can come in another order than the commands.
    let mut waiting: Vec<u64> = (0..20).collect();
    while !waiting.is_empty() {
        let answer = phone.until(|m| m["request"].is_u64()).await;
        assert_eq!(answer["type"], "accepted");
        let place = waiting.iter().position(|n| answer["request"] == *n);
        waiting.remove(place.expect("each has one answer"));
    }
}

#[tokio::test]
async fn an_app_can_ask_whether_it_fits() {
    let passcode = Some(Passcode::new("12345678", "test-key"));
    let (head, body) = fetch(server_with(passcode).await, "/api").await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    let api: Value = serde_json::from_slice(&body).unwrap();
    assert!(api["oldest"].as_u64().unwrap() >= 1);
    assert!(api["oldest"].as_u64() <= api["version"].as_u64());
}

#[tokio::test]
async fn other_websites_cannot_connect() {
    let address = server().await;
    let attempt = async |header: &'static str, value: String| {
        let mut request = format!("ws://{address}/live")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(header, value.parse().unwrap());
        tokio_tungstenite::connect_async(request).await
    };
    for (header, value) in [("origin", "http://evil.example"), ("host", "evil.example")] {
        match attempt(header, value.into()).await {
            Err(tungstenite::Error::Http(response)) => assert_eq!(response.status(), 403),
            other => panic!("{header}: expected a refusal, got {other:?}"),
        }
    }
    assert!(attempt("origin", format!("http://{address}")).await.is_ok());
}

#[tokio::test]
async fn pages_elsewhere_cannot_have_the_pedal_read() {
    let address = server().await;
    for path in [
        "/setlist",
        "/saved",
        "/versions/0",
        "/presets/0",
        "/own-presets",
    ] {
        let request = format!("GET {path}");
        let plain = asked_with(address, &request, "", b"").await;
        assert!(plain.starts_with("HTTP/1.0 403"), "{path}: {plain}");
        let by_the_app = asked(address, &request, b"").await;
        assert!(!by_the_app.starts_with("HTTP/1.0 403"), "{path}");
    }
    // A browser asks first whether another site may send the header. It may not.
    let foreign = "Origin: http://evil.example\r\nAccess-Control-Request-Headers: x-firewalker\r\n";
    let may = asked_with(address, "OPTIONS /setlist", foreign, b"").await;
    assert!(
        !may.to_lowercase().contains("access-control-allow"),
        "{may}"
    );
}

#[tokio::test]
async fn the_servers_own_public_name_works_and_no_other() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(None),
        None,
        None,
        no_website(),
        no_storage(),
        None,
    );
    let app = web::also_known_as(app, "pedal.example.com".parse().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    // As a browser asks: for a name, from a page of that name.
    let connects = async |host: &str, page: &str| {
        let mut request = format!("ws://{address}/live")
            .into_client_request()
            .unwrap();
        let headers = request.headers_mut();
        headers.insert("host", host.parse().unwrap());
        headers.insert("origin", format!("http://{page}").parse().unwrap());
        tokio_tungstenite::connect_async(request).await.is_ok()
    };
    for host in [
        "pedal.example.com",
        "Pedal.example.com:80",
        "192.168.1.20",
        "firewalker.local",
    ] {
        assert!(connects(host, host).await, "{host}");
    }
    for host in [
        "example.com",
        "x.pedal.example.com",
        "pedal.example.com.evil.example",
    ] {
        assert!(!connects(host, host).await, "{host}");
    }
    assert!(!connects("pedal.example.com", "evil.example").await);
}

/// What is announced as too large is refused at once. The server does not wait for the rest of it, which
/// may never come and would stay in its memory.
#[tokio::test]
async fn a_large_message_is_refused_before_it_is_there() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let address = server_with(None).await;
    let mut socket = TcpStream::connect(address).await.unwrap();
    let hello = format!(
        "GET /live HTTP/1.1\r\nHost: {address}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    socket.write_all(hello.as_bytes()).await.unwrap();
    // The beginning of a text of 15 MB: its kind, its length and its mask.
    let mut start = vec![0x81, 0xff];
    start.extend(15_000_000_u64.to_be_bytes());
    start.extend([0; 4]);
    socket.write_all(&start).await.unwrap();
    let hangs_up = async {
        let mut heard = vec![0; 64 * 1024];
        while !matches!(socket.read(&mut heard).await, Ok(0) | Err(_)) {}
    };
    let waited = tokio::time::timeout(Duration::from_secs(5), hangs_up).await;
    assert!(waited.is_ok(), "it waits for the rest");
}

#[tokio::test]
async fn a_phone_needs_the_passcode() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let address = server_with(Some(Passcode::new("12345678", "test-key"))).await;
    let ask = async |request: String| {
        let mut socket = TcpStream::connect(address).await.unwrap();
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        socket.read_to_string(&mut answer).await.unwrap();
        answer
    };
    let get = |path: &str, cookie: &str| {
        format!(
            "GET {path} HTTP/1.1\r\nHost: {address}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        )
    };
    let sign_in = |code: &str, origin: &str| {
        let length = code.len();
        format!(
            "POST /passcode HTTP/1.1\r\nHost: {address}\r\nOrigin: {origin}\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n{code}"
        )
    };
    let own = format!("http://{address}");
    assert!(ask(get("/", "")).await.starts_with("HTTP/1.1 200"));
    for cookie in ["", "firewalker=", "firewalker=wrong", "other=test-key"] {
        for path in ["/models", "/live", "/pictures/x.png"] {
            let answer = ask(get(path, cookie)).await;
            assert!(
                answer.starts_with("HTTP/1.1 401"),
                "{path} {cookie}: {answer}"
            );
        }
    }
    let wrong = ask(sign_in("00000000", &own)).await;
    assert!(wrong.starts_with("HTTP/1.1 401") && !wrong.contains("test-key"));
    let elsewhere = ask(sign_in("12345678", "http://evil.example")).await;
    assert!(elsewhere.starts_with("HTTP/1.1 403"));
    let right = ask(sign_in("12345678", &own)).await;
    assert!(right.starts_with("HTTP/1.1 204") && right.contains("firewalker=test-key;"));
    let inside = ask(get("/models", "a=b; firewalker=test-key")).await;
    assert!(inside.starts_with("HTTP/1.1 200"), "{inside}");
}

/// What the server answers: the first line and headers, then the body.
async fn fetch(address: SocketAddr, path: &str) -> (String, Vec<u8>) {
    fetch_with(address, path, "").await
}

/// What the app sends along, and no other website can.
const OWN_MARK: &str = "X-Firewalker: 1\r\n";

/// `more` is any further headers, each ending its line.
async fn fetch_with(address: SocketAddr, path: &str, more: &str) -> (String, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut socket = TcpStream::connect(address).await.unwrap();
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n{more}\r\n");
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut answer = vec![];
    socket.read_to_end(&mut answer).await.unwrap();
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(answer[..split].to_vec()).unwrap();
    (head.to_lowercase(), answer[split + 4..].to_vec())
}

#[tokio::test]
async fn the_app_is_served_whole() {
    let address = server().await;
    let (_, page) = fetch(address, "/").await;
    let page = String::from_utf8(page).unwrap();
    for (path, kind) in [
        ("/", "text/html"),
        ("/app.css", "text/css"),
        ("/app.js", "text/javascript"),
        ("/manifest.webmanifest", "application/manifest+json"),
        ("/logo.svg", "image/svg+xml"),
        ("/microphone.svg", "image/svg+xml"),
        ("/stripes.svg", "image/svg+xml"),
        ("/stripes-yellow.svg", "image/svg+xml"),
        ("/stripes-white.svg", "image/svg+xml"),
        ("/icon-180.png", "image/png"),
        ("/icon-512.png", "image/png"),
    ] {
        let (head, body) = fetch(address, path).await;
        assert!(head.starts_with("http/1.1 200"), "{path}: {head}");
        assert!(head.contains(&format!("content-type: {kind}")), "{path}");
        // Nothing from elsewhere runs in it, and an update shows at once.
        let own = format!("connect-src 'self' ws://{address} wss://{address}; frame-ancestors");
        assert!(head.contains("content-security-policy: default-src 'self'"));
        assert!(head.contains(&own), "{head}");
        assert!(head.contains("x-content-type-options: nosniff"));
        assert!(head.contains("cache-control: no-cache"));
        assert!(!body.is_empty(), "{path}");
    }
    // Everything the page refers to is one of them.
    let links = page
        .split("href=\"")
        .chain(page.split("src=\""))
        .skip(1)
        .filter(|rest| rest.starts_with('/'))
        .map(|rest| rest.split('"').next().unwrap());
    let mut count = 0;
    for link in links {
        let (head, _) = fetch(address, link).await;
        assert!(head.starts_with("http/1.1 200"), "{link}: {head}");
        count += 1;
    }
    assert!(count >= 6, "{count}");
    let (_, build) = fetch(address, "/build").await;
    let build = String::from_utf8(build).unwrap();
    let short = build.len() >= 7 && build.chars().all(|c| c.is_ascii_hexdigit());
    assert!(short || build == "unknown", "{build}");
    let (_, uptime) = fetch(address, "/uptime").await;
    let uptime: Option<u64> = serde_json::from_slice(&uptime).unwrap();
    assert_eq!(
        uptime.is_some(),
        std::path::Path::new("/proc/uptime").exists()
    );
    // Without anything that measures, as here, or where the computer does not tell.
    let (_, usage) = fetch(address, "/usage/day").await;
    let usage: Value = serde_json::from_slice(&usage).unwrap();
    assert_eq!(usage["samples"], Value::Null);
    let (_, resources) = fetch(address, "/resources").await;
    assert_eq!(resources, b"null");
}

#[tokio::test]
async fn amps_and_effects_are_served_if_there_are_any() {
    // None here, as when somebody has not made the line6-data folder.
    let address = server().await;
    for path in ["/models", "/photos"] {
        assert_eq!(fetch(address, path).await.1, b"[]", "{path}");
    }
    for path in ["/models/HD2_DistMinotaur", "/pictures/x.png", "/nothing"] {
        let (head, _) = fetch(address, path).await;
        assert!(head.starts_with("http/1.1 404"), "{path}: {head}");
    }

    let address = server_with_gear().await;
    let read = async |path: &str| -> Value {
        let (head, body) = fetch(address, path).await;
        assert!(head.starts_with("http/1.1 200"), "{path}: {head}");
        serde_json::from_slice(&body).unwrap()
    };
    let list = read("/models").await;
    assert!(list.as_array().unwrap().len() > 50);
    let drive = read("/models/HD2_DistMinotaur").await;
    assert_eq!(drive["options"][0]["name"], "Gain");
    assert_ne!(drive["about"]["about"].as_str().unwrap(), "");
    assert_ne!(drive["options"][0]["note"].as_str().unwrap(), "");
    let photo = read("/photos").await[0]["file"]
        .as_str()
        .unwrap()
        .to_string();
    let picture = |ending: &str| {
        let mut pictures = list.as_array().unwrap().iter();
        pictures.find_map(|m| {
            let picture = m["picture"].as_str()?;
            picture.ends_with(ending).then(|| picture.to_string())
        })
    };
    for (file, kind) in [
        (photo, "image/jpeg"),
        (picture(".png").unwrap(), "image/png"),
        (picture(".svg").unwrap(), "image/svg+xml"),
    ] {
        let path = format!("/pictures/{}", file.replace(' ', "%20"));
        let (head, body) = fetch(address, &path).await;
        assert!(
            head.contains(&format!("content-type: {kind}")),
            "{path}: {head}"
        );
        assert!(head.contains("cache-control: max-age=86400"));
        assert!(body.len() > 100);
        // A day later the phone asks again, and may keep it for another.
        let kept = format!("If-None-Match: {}\r\n", tag_in(&head));
        let (head, nothing) = fetch_with(address, &path, &kept).await;
        assert!(head.starts_with("http/1.1 304"), "{path}: {head}");
        assert!(head.contains("cache-control: max-age=86400"));
        assert!(nothing.is_empty(), "{path}");
    }
    for path in ["/models/none", "/pictures/..%2Freal-names.json"] {
        let (head, _) = fetch(address, path).await;
        assert!(head.starts_with("http/1.1 404"), "{path}: {head}");
    }
}

#[tokio::test]
async fn there_is_something_to_look_through_without_a_pedal() {
    let address = server().await;
    let all: Value = serde_json::from_slice(&fetch(address, "/placeholder").await.1).unwrap();
    assert_eq!(all["stored"][0]["blocks"], all["state"]["blocks"]);
    // It can have Line 6's names in it, so it is not for everyone.
    let address = server_with(Some(Passcode::new("12345678", "test-key"))).await;
    let (head, _) = fetch(address, "/placeholder").await;
    assert!(head.starts_with("http/1.1 401"));
}

#[tokio::test]
async fn an_app_can_have_what_new_blocks_are_like() {
    let (head, _) = fetch(server().await, "/new-blocks").await;
    assert!(head.starts_with("http/1.1 404"), "there is no gear: {head}");

    let address = server_with_gear().await;
    let read = async |path: &str| -> Value {
        serde_json::from_slice(&fetch(address, path).await.1).unwrap()
    };
    let (new, list) = (read("/new-blocks").await, read("/models").await);
    assert_eq!(new["format"], 1);
    let choices = list.as_array().unwrap().iter();
    for choice in choices.flat_map(|m| m["choices"].as_array().unwrap()) {
        for number in [&choice["model"], &choice["cab"]] {
            let Some(number) = number.as_u64() else {
                continue;
            };
            let known = &new["blocks"][number.to_string()];
            let params = known["block"]["params"].as_array().unwrap();
            let ways = known["ways"].as_array().unwrap();
            assert_eq!(params.len(), ways.len(), "{number}");
            for (param, way) in params.iter().zip(ways) {
                let is_menu = param["options"]
                    .as_array()
                    .is_some_and(|all| !all.is_empty());
                let written = way.as_u64().map(|place| &new["ways"][place as usize]);
                assert_eq!(written.is_none(), is_menu, "{}", param["name"]);
            }
        }
    }
    let called = |id: &str| {
        let mut blocks = new["blocks"].as_object().unwrap().values();
        blocks.find(|b| b["block"]["model"] == id).unwrap().clone()
    };
    let wah = called("HD2_WahUKWah846");
    assert_eq!(wah["is_on"], false);
    assert_eq!(wah["assignments"][0]["controller"]["number"], 8);
    assert_eq!(wah["assignments"][1]["controller"]["kind"], "pedal");
    assert_eq!(wah["assignments"][1]["travel"]["max"], 1.0);
    let gate = called("HD2_GateNoiseGate");
    assert_eq!(gate["is_on"], true);
    assert_eq!(gate["assignments"], serde_json::json!([]));
}

#[tokio::test]
async fn the_own_presets_can_be_looked_through_without_a_pedal() {
    use firewalker::backup::{Kind, Library};
    use firewalker::fingerprint::fingerprint;
    let address = server_with_gear().await;
    let none = fetch_with(address, "/own-presets", OWN_MARK).await.1;
    assert_eq!(none, b"null", "a pretend pedal has no backups");

    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&sample).unwrap());
    let folder = std::env::temp_dir().join(format!("firewalker-own-{}", std::process::id()));
    let library = Library::new(folder.clone());
    let pedal = SimulatedPedal::with_models(models.clone());
    let passcode = Some(Passcode::new("12345678", "test-key"));
    let locked = serve_with(pedal, None, Some(library.clone()), passcode).await;
    let (head, _) = fetch_with(locked, "/own-presets", OWN_MARK).await;
    assert!(
        head.starts_with("http/1.1 401"),
        "they are not for everyone"
    );

    let pedal = SimulatedPedal::with_models(models.clone());
    let address = serve_with(pedal, Some(models), Some(library.clone()), None).await;
    let own = async || -> Value {
        serde_json::from_slice(&fetch_with(address, "/own-presets", OWN_MARK).await.1).unwrap()
    };
    assert_eq!(own().await, Value::Null, "nothing was backed up yet");
    let rig = include_bytes!("fixtures/full-rig.hxpreset");
    let back_up = |name: &str| {
        let mut backup = library.begin("HX Stomp XL", Kind::Presets).unwrap();
        backup.add(0, name, Some(rig)).unwrap();
        backup.add(1, "New Preset", None).unwrap();
        backup.add(2, "Broken", Some(b"cannot be read")).unwrap();
        backup.add(900, "Nowhere", Some(rig)).unwrap();
        backup.finish().unwrap();
    };
    back_up("Lead");
    let first = own().await;
    assert_eq!(own().await, first);
    back_up("Lead again");
    let second = own().await;
    std::fs::remove_dir_all(&folder).unwrap();

    assert!(first["taken"].as_i64().unwrap() > 1_700_000_000);
    assert_eq!(first["presets"].as_array().unwrap().len(), 128);
    assert_eq!(first["stored"].as_array().unwrap().len(), 128);
    assert_eq!(first["presets"][0]["name"], "Lead");
    let unused = [0, 1, 2, 3].map(|index| first["presets"][index]["unused"] == true);
    assert_eq!(unused, [false, true, false, true]);
    let damaged = [0, 1, 2, 3].map(|index| first["stored"][index]["is_damaged"] == true);
    assert_eq!(damaged, [false, false, true, false]);
    assert_eq!(second["presets"][0]["name"], "Lead again", "the newest one");
    let prints = |own: &Value| -> Vec<Option<String>> {
        serde_json::from_value(own["fingerprints"].clone()).unwrap()
    };
    let (before, after) = (prints(&first), prints(&second));
    assert_eq!(before.len(), 128);
    assert_eq!(before[0], Some(fingerprint("Lead", Some(rig))));
    assert_eq!(before[1], Some(fingerprint("New Preset", None)));
    assert_eq!(
        before[2],
        Some(fingerprint("Broken", Some(b"cannot be read")))
    );
    assert_eq!(before[3], None, "the backup says nothing of that slot");
    assert_ne!(before[0], after[0], "it has another name now");
    assert_eq!(before[1..], after[1..]);

    let preset = &first["stored"][0];
    let blocks = preset["blocks"].as_array().unwrap();
    let params = blocks.iter().flat_map(|b| b["params"].as_array().unwrap());
    assert!(params.count() > blocks.len(), "with their knobs");
    let snapshots = preset["snapshots"].as_array().unwrap();
    assert!(snapshots.len() > preset["snapshot"].as_u64().unwrap() as usize);
    for snapshot in snapshots {
        assert_eq!(snapshot["enabled"].as_array().unwrap().len(), blocks.len());
    }
    let footswitches = preset["footswitches"].as_array().unwrap();
    assert!((1..=8).eq(footswitches.iter().map(|f| f["number"].as_u64().unwrap())));
}

#[tokio::test]
async fn backups_can_be_looked_through() {
    let address = server().await;
    assert_eq!(fetch(address, "/backups").await.1, b"[]");
    let (head, _) = fetch(address, "/backups/any").await;
    assert!(head.starts_with("http/1.1 404"));

    let folder = std::env::temp_dir().join(format!("firewalker-web-{}", std::process::id()));
    let library = firewalker::backup::Library::new(folder.clone());
    let mut backup = library
        .begin("HX Stomp XL", firewalker::backup::Kind::Presets)
        .unwrap();
    backup.add(0, "Lead", Some(b"one")).unwrap();
    backup.add(1, "New Preset", None).unwrap();
    backup
        .add(2, "New Preset", Some(b"cannot be read"))
        .unwrap();
    backup.finish().unwrap();
    let address = serve_with(SimulatedPedal::new(), None, Some(library), None).await;
    let list: Value = serde_json::from_slice(&fetch(address, "/backups").await.1).unwrap();
    let id = list[0]["id"].as_str().unwrap();
    let path = format!("/backups/{}", id.replace(' ', "%20"));
    let presets: Value = serde_json::from_slice(&fetch(address, &path).await.1).unwrap();
    let mut heads = vec![];
    for bad in ["..", "..%2F..", "none"] {
        heads.push(fetch(address, &format!("/backups/{bad}")).await.0);
    }
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(list[0]["presets"], 1);
    assert_eq!(list[0]["replaced"], false);
    assert_eq!(presets[0]["name"], "Lead");
    assert_eq!(presets[1]["file"], Value::Null);
    let sounds = [0, 1, 2].map(|at| presets[at]["has_sound"] == true);
    assert_eq!(sounds, [true, false, true], "if in doubt, it has one");
    assert!(heads.iter().all(|head| head.starts_with("http/1.1 404")));
}

#[tokio::test]
async fn how_many_backups_to_keep_is_chosen_from_the_app_only() {
    let folder = std::env::temp_dir().join(format!("firewalker-most-{}", std::process::id()));
    let library = firewalker::backup::Library::new(folder.clone());
    for _ in 0..3 {
        let kind = firewalker::backup::Kind::Replaced;
        let mut backup = library.begin("HX Stomp XL", kind).unwrap();
        backup.add_setting(16, 1.into());
        backup.finish().unwrap();
    }
    let address = serve_with(SimulatedPedal::new(), None, Some(library.clone()), None).await;
    let json = "X-Firewalker: 1\r\nContent-Type: application/json\r\n";
    let most = async || String::from_utf8(fetch(address, "/most-backups").await.1).unwrap();
    assert_eq!(most().await, r#"{"most":null}"#);
    let count: Value = serde_json::from_slice(&fetch(address, "/most-backups/2").await.1).unwrap();
    assert_eq!(count["going"], 1);
    let oldest = &library.going(2)[0];
    let until = oldest[..19].replace(' ', "T").replace('.', ":");
    assert_eq!(count["until"], until);
    let foreign = "Origin: http://evil.example\r\nContent-Type: application/json\r\n";
    let answers = [
        (foreign, r#"{"most":2}"#, "403"),
        (json, r#"{"most":0}"#, "422"),
        (json, r#"{"most":"all"}"#, "422"),
        (json, r#"{"most":2}"#, "204"),
    ];
    for (headers, body, right) in answers {
        let answer = asked_with(address, "POST /most-backups", headers, body.as_bytes()).await;
        assert_eq!(answer.split(' ').nth(1), Some(right), "{headers} {body}");
    }
    assert_eq!(most().await, r#"{"most":2}"#);
    assert_eq!(library.most(), Some(2));
    assert_eq!(
        library.list().len(),
        3,
        "it is the pedal's thread that removes them"
    );
    // Whoever may only look deletes nothing.
    let to_look = SimulatedPedal::new().read_only(true);
    let address = serve_with(to_look, None, Some(library.clone()), None).await;
    let answer = asked_with(address, "POST /most-backups", json, br#"{"most":3}"#).await;
    assert!(answer.contains(" 422") && answer.contains("only lets you look"));
    assert_eq!(library.most(), Some(2));
    std::fs::remove_dir_all(&folder).unwrap();
    // A pretend pedal has no backups.
    let address = server().await;
    assert_eq!(
        fetch(address, "/most-backups/2").await.1,
        br#"{"going":0,"until":null}"#
    );
    let answer = asked_with(address, "POST /most-backups", json, br#"{"most":2}"#).await;
    assert_eq!(answer.split(' ').nth(1), Some("404"));
}

#[tokio::test]
async fn how_many_versions_to_keep_is_chosen_from_the_app_only() {
    let folder = std::env::temp_dir().join(format!("firewalker-versions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let library = firewalker::backup::Library::new(folder.clone());
    for (slot, count) in [(0, 12), (1, 11), (2, 3)] {
        for number in 0..count {
            let bytes = format!("{slot} {number}");
            // With a name each, as two can be made within one millisecond.
            let name = format!("Lead {number}");
            library.keep(slot, &name, bytes.as_bytes()).unwrap();
        }
    }
    let address = serve_with(SimulatedPedal::new(), None, Some(library.clone()), None).await;
    let json = "X-Firewalker: 1\r\nContent-Type: application/json\r\n";
    let most = async || String::from_utf8(fetch(address, "/most-versions").await.1).unwrap();
    assert_eq!(most().await, r#"{"most":10,"chosen":false}"#);
    let count: Value =
        serde_json::from_slice(&fetch(address, "/most-versions/10").await.1).unwrap();
    assert_eq!((&count["going"], &count["presets"]), (&json!(3), &json!(2)));
    assert_eq!(count["until"].as_str().unwrap().len(), 19);
    let foreign = "Origin: http://evil.example\r\nContent-Type: application/json\r\n";
    let answers = [
        (foreign, r#"{"most":2}"#, "403"),
        (json, r#"{"most":0}"#, "422"),
        (json, r#"{"most":1001}"#, "422"),
        (json, r#"{"most":"all"}"#, "422"),
        // Left out by mistake, it must not count as a choice.
        (json, "{}", "422"),
        (json, r#"{"most":null}"#, "204"),
        (json, r#"{"most":5}"#, "204"),
    ];
    for (headers, body, right) in answers {
        let answer = asked_with(address, "POST /most-versions", headers, body.as_bytes()).await;
        assert_eq!(answer.split(' ').nth(1), Some(right), "{headers} {body}");
    }
    assert_eq!(most().await, r#"{"most":5,"chosen":true}"#);
    assert_eq!(
        library.versions_going(5).len(),
        13,
        "only the pedal's thread removes them"
    );
    let to_look = SimulatedPedal::new().read_only(true);
    let address = serve_with(to_look, None, Some(library.clone()), None).await;
    let answer = asked_with(address, "POST /most-versions", json, br#"{"most":3}"#).await;
    assert!(answer.contains(" 422") && answer.contains("only lets you look"));
    assert_eq!(library.versions_going(5).len(), 13);
    std::fs::remove_dir_all(&folder).unwrap();
    // A pretend pedal has none.
    let address = server().await;
    let none = fetch(address, "/most-versions").await.1;
    assert_eq!(none, br#"{"most":null,"chosen":true}"#);
    let none = fetch(address, "/most-versions/2").await.1;
    assert_eq!(none, br#"{"going":0,"presets":0,"until":null}"#);
    let answer = asked_with(address, "POST /most-versions", json, br#"{"most":2}"#).await;
    assert_eq!(answer.split(' ').nth(1), Some("404"));
}

#[tokio::test]
async fn a_quiet_phone_still_hears_from_the_server() {
    let (mut phone, _) = Phone::join(server().await).await;
    phone.next("tick").await;
    phone.next("tick").await;
}

#[tokio::test]
async fn every_command_works_from_a_phone() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let drive = models.list().iter().find(|m| m.name == "Minotaur").unwrap();
    let number = drive.choices[0].model;
    let amps = models.clone();
    let models_named =
        |name: &str| amps.list().iter().find(|m| m.name == name).unwrap().choices[0].clone();
    let address = serve(
        SimulatedPedal::with_models(models.clone()),
        Some(models),
        None,
    )
    .await;
    let (mut phone, state) = Phone::join(address).await;
    let epoch = &state["epoch"];
    let is_state = |m: &Value| m["type"] == "state";

    phone
        .send(json!({"type": "select_snapshot", "epoch": epoch, "index": 2}))
        .await;
    phone.until(|m| is_state(m) && m["snapshot"] == 2).await;
    phone
        .send(json!({"type": "set_enabled", "epoch": epoch, "block": 0, "enabled": false}))
        .await;
    phone
        .until(|m| is_state(m) && m["blocks"][0]["enabled"] == false)
        .await;
    phone
        .send(json!({"type": "set_tempo", "epoch": epoch, "bpm": 99.0}))
        .await;
    phone.until(|m| is_state(m) && m["tempo"] == 99.0).await;

    // Each of these is a command, and what it leads to.
    let lowest = &state["blocks"][0]["params"][0]["min"];
    let pedal = json!({"kind": "pedal", "number": 2});
    let steps = [
        (
            json!({"type": "assign_switch", "number": 4}),
            json!({"kind": "footswitch", "number": 4}),
        ),
        (
            json!({"type": "assign_midi", "cc": 20}),
            json!({"kind": "midi", "number": 20}),
        ),
        (
            json!({"type": "assign_control", "param": 0, "controller": pedal}),
            pedal.clone(),
        ),
    ];
    for (mut command, controller) in steps {
        command["epoch"] = epoch.clone();
        command["block"] = json!(0);
        phone.send(command).await;
        phone
            .until(|m| {
                is_state(m)
                    && (m["assignments"].as_array().unwrap().iter())
                        .any(|a| a["block"] == 0 && a["controller"] == controller)
            })
            .await;
    }
    phone
        .send(json!({
            "type": "set_travel", "epoch": epoch, "block": 0, "param": 0, "end": "max", "value": lowest
        }))
        .await;
    phone
        .until(|m| {
            is_state(m)
                && (m["assignments"].as_array().unwrap().iter())
                    .any(|a| a["travel"]["max"] == *lowest)
        })
        .await;
    let footswitch = json!({"number": 4, "name": "Quiet", "momentary": true, "color": 2});
    phone
        .send(json!({"type": "set_footswitch", "epoch": epoch, "footswitch": footswitch}))
        .await;
    phone
        .until(|m| is_state(m) && m["footswitches"].as_array().unwrap().contains(&footswitch))
        .await;

    let count = state["blocks"].as_array().unwrap().len();
    let has =
        |m: &Value, count: usize| is_state(m) && m["blocks"].as_array().unwrap().len() == count;
    let spot = &state["spots"][0]["id"];
    phone
        .send(json!({"type": "add_block", "epoch": epoch, "spot": spot, "model": number}))
        .await;
    let state = phone.until(|m| has(m, count + 1)).await;
    let other = models_named("US Double Nrm");
    phone
        .send(json!({
            "type": "change_block", "epoch": state["epoch"], "block": spot,
            "model": other.model, "cab": other.cab
        }))
        .await;
    let state = phone.until(|m| has(m, count + 2)).await;
    phone
        .send(json!({"type": "remove_block", "epoch": state["epoch"], "block": spot}))
        .await;
    phone.until(|m| has(m, count)).await;

    phone
        .send(json!({"type": "press_panel", "action": "next_snapshot"}))
        .await;
    phone.until(|m| is_state(m) && m["snapshot"] == 3).await;
    phone.send(json!({"type": "back_up"})).await;
    let error = phone.next("error").await;
    assert_eq!(error["message"], "Only a real pedal can be backed up.");

    for connected in [false, true] {
        phone
            .send(json!({"type": "set_connected", "connected": connected}))
            .await;
        phone
            .until(|m| {
                is_state(m) && m["released"] == !connected && m["problem"].is_null() == connected
            })
            .await;
    }

    // Deleting what is playing loses its unsaved changes, and needs a yes.
    let mut delete = json!({"type": "delete_preset", "index": 0, "name": "Glass Morning"});
    phone.send(delete.clone()).await;
    let error = phone.next("error").await;
    assert!(error["message"].as_str().unwrap().contains("not deleted"));
    let other = json!({"type": "delete_preset", "index": 1, "name": "Brick House"});
    phone.send(other).await;
    let list = phone.next("presets").await;
    assert_eq!(list["presets"][1]["name"], "New Preset");
    delete["discard"] = json!(true);
    phone.send(delete).await;
    phone.until(|m| has(m, 0) && m["edited"] == false).await;
    phone
        .send(json!({"type": "select_preset", "index": 2}))
        .await;
    let state = phone.until(|m| is_state(m) && m["preset"] == 2).await;
    phone
        .send(json!({"type": "set_tempo", "epoch": state["epoch"], "bpm": 99.0}))
        .await;
    phone.until(|m| is_state(m) && m["edited"] == true).await;

    // It has unsaved changes, so putting back what is playing needs a yes.
    let all = json!({"type": "restore", "backup": "x"});
    let playing = json!({"type": "restore", "backup": "x", "index": 2});
    for command in [all, playing] {
        phone.send(command).await;
        let error = phone.next("error").await;
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("unsaved changes")
        );
    }
    let other = json!({"type": "restore", "backup": "x", "index": 1});
    let agreed = json!({"type": "restore", "backup": "x", "discard": true});
    for command in [other, agreed] {
        phone.send(command).await;
        let error = phone.next("error").await;
        assert_eq!(error["message"], "Only a real pedal can be restored.");
    }
}

#[tokio::test]
async fn a_preset_moves_to_another_slot() {
    let (mut phone, state) = Phone::join(server().await).await;
    let go = |from: usize, to: usize, name: &str, more: &Value| {
        let mut command = json!({"type": "move_preset", "from": from, "to": to, "name": name});
        for (key, value) in more.as_object().unwrap() {
            command[key] = value.clone();
        }
        command
    };
    let names = |list: &Value| {
        let all = list["presets"].as_array().unwrap().iter().take(4);
        all.map(|p| p["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    phone
        .send(json!({"type": "set_tempo", "epoch": state["epoch"], "bpm": 99.0}))
        .await;
    phone
        .until(|m| m["type"] == "state" && m["edited"] == true)
        .await;
    // One that leaves what is playing alone needs no yes.
    phone.send(go(1, 2, "Brick House", &json!({}))).await;
    let list = phone.next("presets").await;
    assert_eq!(
        names(&list),
        ["Glass Morning", "Two Amps", "Brick House", "Velvet Room"]
    );
    for (command, why) in [
        (go(3, 0, "Velvet Room", &json!({})), "unsaved changes"),
        (go(3, 1, "Glass Morning", &json!({})), "Another preset"),
        (go(3, 3, "Velvet Room", &json!({})), "already"),
        (go(3, 128, "Velvet Room", &json!({})), "no such slot"),
    ] {
        phone.send(command).await;
        let error = phone.next("error").await;
        assert!(error["message"].as_str().unwrap().contains(why), "{error}");
    }
    phone
        .send(go(3, 0, "Velvet Room", &json!({"discard": true})))
        .await;
    let list = phone.next("presets").await;
    assert_eq!(
        names(&list),
        ["Velvet Room", "Glass Morning", "Two Amps", "Brick House"]
    );
    phone
        .until(|m| m["type"] == "state" && m["preset"] == 1 && m["edited"] == false)
        .await;
    phone
        .send(go(0, 3, "Velvet Room", &json!({"swap": true})))
        .await;
    let list = phone.next("presets").await;
    assert_eq!(
        names(&list),
        ["Brick House", "Glass Morning", "Two Amps", "Velvet Room"]
    );
}

#[tokio::test]
async fn changes_are_saved_as_a_new_preset() {
    let (mut phone, state) = Phone::join(server().await).await;
    let epoch = state["epoch"].clone();
    let save =
        |to: usize, name: &str| json!({"type": "save_as", "epoch": epoch, "to": to, "name": name});
    phone
        .send(json!({"type": "select_snapshot", "epoch": epoch, "index": 2}))
        .await;
    phone
        .send(json!({"type": "set_tempo", "epoch": epoch, "bpm": 91}))
        .await;
    for (command, why) in [
        (save(2, "Other"), "There is a sound"),
        (save(0, "Other"), "There is a sound"),
        (save(128, "Other"), "no such slot"),
        (save(100, "New Preset"), "Choose another name"),
    ] {
        phone.send(command).await;
        let error = phone.next("error").await;
        assert!(error["message"].as_str().unwrap().contains(why), "{error}");
    }
    phone.send(save(100, "Other")).await;
    let list = phone.next("presets").await;
    assert_eq!(list["presets"][0]["name"], "Glass Morning");
    assert_eq!(list["presets"][100]["name"], "Other");
    let new = phone
        .until(|m| m["type"] == "state" && m["preset"] == 100)
        .await;
    assert_eq!(new["edited"], false);
    assert_eq!((&new["tempo"], &new["snapshot"]), (&json!(91.0), &json!(2)));
    assert_eq!(new["can_undo"], false, "nothing goes on from before");
    phone
        .send(json!({"type": "select_preset", "index": 0}))
        .await;
    let old = phone
        .until(|m| m["type"] == "state" && m["preset"] == 0)
        .await;
    assert_eq!(old["tempo"], state["tempo"]);
}

#[tokio::test]
async fn a_preset_is_copied_to_a_blank_slot() {
    let (mut phone, _) = Phone::join(server().await).await;
    let copy = |from: usize, to: usize, name: &str| {
        let mut command = json!({"type": "copy_preset", "name": name});
        command["from"] = from.into();
        command["to"] = to.into();
        command
    };
    phone.send(copy(1, 100, "Brick House")).await;
    let list = phone.next("presets").await;
    assert_eq!(list["presets"][1]["name"], "Brick House");
    assert_eq!(list["presets"][100]["name"], "Brick House");
    for (command, why) in [
        (copy(1, 2, "Brick House"), "There is a sound"),
        (copy(1, 100, "Brick House"), "There is a sound"),
        (copy(1, 1, "Brick House"), "There is a sound"),
        (copy(1, 101, "Glass Morning"), "Another preset"),
        (copy(1, 128, "Brick House"), "no such slot"),
        (copy(128, 1, "Brick House"), "no such slot"),
    ] {
        phone.send(command).await;
        let error = phone.next("error").await;
        assert!(error["message"].as_str().unwrap().contains(why), "{error}");
    }

    // A blank slot in which somebody is just building a sound.
    phone
        .send(json!({"type": "select_preset", "index": 110}))
        .await;
    let blank = phone
        .until(|m| m["type"] == "state" && m["preset"] == 110)
        .await;
    phone.send(copy(1, 110, "Brick House")).await;
    let copied = phone
        .until(|m| m["type"] == "state" && m["epoch"] != blank["epoch"])
        .await;
    assert_ne!(copied["blocks"], json!([]), "and it is played");
    phone
        .send(json!({"type": "select_preset", "index": 111}))
        .await;
    let blank = phone
        .until(|m| m["type"] == "state" && m["preset"] == 111)
        .await;
    phone
        .send(json!({"type": "set_tempo", "epoch": blank["epoch"], "bpm": 99.0}))
        .await;
    phone
        .until(|m| m["type"] == "state" && m["edited"] == true)
        .await;
    phone.send(copy(1, 111, "Brick House")).await;
    let error = phone.next("error").await;
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("There is a sound"), "{error}");
}

/// The way the program itself answers, with little patience.
async fn answered() -> SocketAddr {
    answered_with(Limits {
        request: Duration::from_millis(300),
        ..Limits::default()
    })
    .await
}

/// The same, keeping to these limits.
async fn answered_with(limits: Limits) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(None),
        None,
        None,
        no_website(),
        no_storage(),
        Some(Passcode::new("12345678", &"k".repeat(32))),
    );
    tokio::spawn(web::serve(listener, app, limits));
    address
}

#[tokio::test]
async fn phones_that_come_through_nginx_need_the_passcode_too() {
    let address = answered_with(Limits::default()).await;
    let status = async |from: &str| {
        let answer = asked_with(address, "GET /models", from, b"").await;
        answer.split(' ').nth(1).unwrap().to_owned()
    };
    assert_eq!(status("").await, "200", "this computer itself");
    for from in ["192.168.1.20", "2001:db8::5", "nonsense", ""] {
        let from = format!("X-Real-IP: {from}\r\n");
        assert_eq!(status(&from).await, "401", "{from}");
    }
}

#[tokio::test]
async fn nobody_can_hold_on_to_a_connection_without_asking() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let address = answered().await;
    let mut waiting = vec![];
    for asked in ["", "GET / HTTP/1.1\r\nHost: "] {
        let mut socket = TcpStream::connect(address).await.unwrap();
        socket.write_all(asked.as_bytes()).await.unwrap();
        waiting.push(socket);
    }
    // This computer needs no passcode, and a live connection stays open.
    let (mut phone, state) = Phone::join(address).await;
    for mut socket in waiting {
        let mut answer = vec![];
        let closed = socket.read_to_end(&mut answer);
        let in_time = tokio::time::timeout(Duration::from_secs(3), closed).await;
        assert!(in_time.is_ok(), "it was let go of");
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let command = json!({"type": "set_tempo", "epoch": state["epoch"], "bpm": 99.0});
    phone.send(command).await;
    phone.until(|m| m["tempo"] == 99.0).await;
}

#[tokio::test]
async fn a_passcode_of_any_length_is_not_read() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let address = answered().await;
    let mut socket = TcpStream::connect(address).await.unwrap();
    let body = "1".repeat(1000);
    let request = format!(
        "POST /passcode HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut answer = [0; 12];
    socket.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"HTTP/1.1 400");
}

#[tokio::test]
async fn other_sites_cannot_use_its_files() {
    let (head, _) = fetch(server().await, "/logo.svg").await;
    let head = head.to_lowercase();
    assert!(head.contains("cross-origin-resource-policy: same-origin"));
    assert!(head.contains("referrer-policy: no-referrer"));
    assert!(!head.contains("access-control-allow"));
}

#[tokio::test]
async fn what_a_phone_already_has_is_not_sent_again() {
    let address = server().await;
    for path in ["/", "/app.js", "/app.css", "/models", "/placeholder"] {
        let (head, body) = fetch(address, path).await;
        let tag = tag_in(&head);
        let (head, nothing) = fetch_with(address, path, &format!("If-None-Match: {tag}\r\n")).await;
        assert!(head.starts_with("http/1.1 304"), "{path}: {head}");
        assert!(head.contains("content-security-policy"), "{path}");
        assert!(nothing.is_empty(), "{path}");
        // One from before an update.
        let (head, again) = fetch_with(address, path, "If-None-Match: \"old\"\r\n").await;
        assert!(head.starts_with("http/1.1 200"), "{path}: {head}");
        assert_eq!(again, body, "{path}");
    }
}

#[tokio::test]
async fn text_is_sent_packed_to_those_who_can_unpack_it() {
    use std::io::Read;
    let address = server_with_gear().await;
    let packed = "Accept-Encoding: gzip, deflate\r\n";
    for path in [
        "/",
        "/app.js",
        "/app.css",
        "/models",
        "/photos",
        "/placeholder",
    ] {
        let (plain_head, plain) = fetch(address, path).await;
        assert!(!plain_head.contains("content-encoding"), "{path}");
        assert!(plain_head.contains("vary: accept-encoding"), "{path}");
        let (head, small) = fetch_with(address, path, packed).await;
        assert!(head.contains("content-encoding: gzip"), "{path}: {head}");
        assert!(small.len() * 2 < plain.len(), "{path}: {}", small.len());
        let mut unpacked = vec![];
        flate2::read::GzDecoder::new(small.as_slice())
            .read_to_end(&mut unpacked)
            .unwrap();
        assert!(unpacked == plain, "{path} is another one");
        // Each has a tag of its own, so nobody is told to use what they cannot read.
        let tag = tag_in(&head);
        assert_ne!(tag, tag_in(&plain_head), "{path}");
        let kept = format!("{packed}If-None-Match: {tag}\r\n");
        let (head, nothing) = fetch_with(address, path, &kept).await;
        assert!(head.starts_with("http/1.1 304"), "{path}: {head}");
        assert!(nothing.is_empty(), "{path}");
    }
    let (head, _) = fetch_with(address, "/icon-180.png", packed).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
}

/// The tag of an answer, with its quotes.
fn tag_in(head: &str) -> &str {
    let tag = head.split("etag: ").nth(1).unwrap();
    tag.split("\r\n").next().unwrap()
}

/// Read until the server hangs up, which it has to do soon.
async fn hung_up_on(socket: &mut TcpStream) -> Vec<u8> {
    use tokio::io::AsyncReadExt;
    let mut answer = vec![];
    let end = socket.read_to_end(&mut answer);
    // A reset also ends it, so how it ended does not matter.
    let in_time = tokio::time::timeout(Duration::from_secs(5), end).await;
    assert!(in_time.is_ok(), "it was not let go of");
    answer
}

#[tokio::test]
async fn a_connection_with_nothing_more_to_say_is_closed() {
    use tokio::io::AsyncWriteExt;
    let address = answered_with(Limits {
        quiet: Duration::from_millis(300),
        ..Limits::default()
    })
    .await;
    let mut socket = TcpStream::connect(address).await.unwrap();
    let request = format!("GET /build HTTP/1.1\r\nHost: {address}\r\n\r\n");
    socket.write_all(request.as_bytes()).await.unwrap();
    let answer = hung_up_on(&mut socket).await;
    assert!(answer.starts_with(b"HTTP/1.1 200"));
}

#[tokio::test]
async fn one_that_takes_nothing_it_asked_for_is_let_go() {
    use tokio::io::AsyncWriteExt;
    let address = answered_with(Limits {
        quiet: Duration::from_millis(300),
        ..Limits::default()
    })
    .await;
    let mut socket = TcpStream::connect(address).await.unwrap();
    // Far more in answers than any computer holds on the way.
    let request = format!("GET /app.js HTTP/1.1\r\nHost: {address}\r\n\r\n").repeat(800);
    let _ = socket.write_all(request.as_bytes()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let answer = hung_up_on(&mut socket).await;
    assert!(answer.len() < 40_000_000, "it did not get all of it");
}

#[tokio::test]
async fn one_address_has_only_so_many_connections() {
    let address = answered_with(Limits {
        from_one: 2,
        local_too: true,
        ..Limits::default()
    })
    .await;
    let _held = [
        TcpStream::connect(address).await.unwrap(),
        TcpStream::connect(address).await.unwrap(),
    ];
    let mut third = TcpStream::connect(address).await.unwrap();
    assert_eq!(hung_up_on(&mut third).await, [] as [u8; 0]);
}

#[test]
fn a_name_the_pedal_cannot_show_is_explained() {
    use firewalker::device::preset_name;
    assert_eq!(preset_name("  My Lead  "), Ok("My Lead"));
    assert_eq!(preset_name("Sixteen letters!"), Ok("Sixteen letters!"));
    for (name, wanted) in [
        ("   ", "needs a name"),
        ("Caf\u{e9}", "plain letters"),
        ("Two\nlines", "plain letters"),
        ("Seventeen letters", "at most 16"),
    ] {
        let error = preset_name(name).unwrap_err();
        assert!(error.contains(wanted), "{name:?}: {error}");
    }
}

/// A pretend pedal that also has files to give, and notes what it is told to import.
struct Filed(SimulatedPedal, Arc<std::sync::Mutex<Vec<(usize, String)>>>);

impl Device for Filed {
    fn inside(&self) -> Vec<Option<Vec<Gear>>> {
        self.0.inside()
    }
    fn presets(&self) -> Vec<PresetEntry> {
        self.0.presets()
    }
    fn state(&self) -> State {
        self.0.state()
    }
    fn select_preset(&mut self, index: usize) -> Result<()> {
        self.0.select_preset(index)
    }
    fn select_snapshot(&mut self, index: usize) -> Result<()> {
        self.0.select_snapshot(index)
    }
    fn set_enabled(&mut self, block: u32, on: bool) -> Result<()> {
        self.0.set_enabled(block, on)
    }
    fn set_param(&mut self, block: u32, param: u32, to: f32) -> Result<()> {
        self.0.set_param(block, param, to)
    }
    fn set_tempo(&mut self, bpm: f32) -> Result<()> {
        self.0.set_tempo(bpm)
    }
    fn add_block(&mut self, a: u32, b: u32, c: Option<u32>) -> Result<()> {
        self.0.add_block(a, b, c)
    }
    fn change_block(&mut self, a: u32, b: u32, c: Option<u32>) -> Result<()> {
        self.0.change_block(a, b, c)
    }
    fn remove_block(&mut self, block: u32) -> Result<()> {
        self.0.remove_block(block)
    }
    fn move_block(&mut self, block: u32, to: u32) -> Result<()> {
        self.0.move_block(block, to)
    }
    fn set_paths(&mut self, paths: &Paths) -> Result<()> {
        self.0.set_paths(paths)
    }
    fn save(&mut self) -> Result<()> {
        self.0.save()
    }
    fn rename(&mut self, name: &str) -> Result<()> {
        self.0.rename(name)
    }
    fn rename_snapshot(&mut self, index: usize, name: &str) -> Result<()> {
        self.0.rename_snapshot(index, name)
    }
    fn copy_snapshot(&mut self, from: usize, to: usize) -> Result<()> {
        self.0.copy_snapshot(from, to)
    }
    fn delete_preset(&mut self, index: usize, name: &str) -> Result<()> {
        self.0.delete_preset(index, name)
    }
    fn move_preset(&mut self, going: Move, name: &str) -> Result<()> {
        self.0.move_preset(going, name)
    }
    fn set_connected(&mut self, connected: bool) -> Result<()> {
        self.0.set_connected(connected)
    }
    fn poll(&mut self) -> Result<bool> {
        self.0.poll()
    }
    fn export(&mut self, index: usize) -> Result<Kept> {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/full-rig.hxpreset"),
        );
        match index {
            0 => Ok(Kept {
                index,
                name: "Full Rig".into(),
                bytes: bytes.ok(),
            }),
            200 => Err("There is no such slot.".into()),
            _ => Ok(Kept {
                index,
                name: "New Preset".into(),
                bytes: None,
            }),
        }
    }
    fn import(&mut self, presets: Vec<Incoming>) -> Result<()> {
        let mut told = self.1.lock().unwrap();
        told.extend(presets.into_iter().map(|p| (p.index, p.name)));
        Ok(())
    }
}

/// A bare request, and all of the answer.
async fn asked(address: SocketAddr, request: &str, body: &[u8]) -> String {
    asked_with(address, request, "X-Firewalker: 1\r\n", body).await
}

/// The same with these headers in place of the app's own.
async fn asked_with(address: SocketAddr, request: &str, headers: &str, body: &[u8]) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = TcpStream::connect(address).await.unwrap();
    let head = format!(
        "{request} HTTP/1.0\r\nHost: {address}\r\n{headers}Content-Length: {}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(b"\r\n").await.unwrap();
    // It may be refused before all of it is sent.
    let _ = stream.write_all(body).await;
    let mut answer = vec![];
    let _ = stream.read_to_end(&mut answer).await;
    String::from_utf8_lossy(&answer).into_owned()
}

/// What comes after the headers.
fn body_of(answer: &str) -> &str {
    answer.split_once("\r\n\r\n").unwrap().1
}

#[tokio::test]
async fn presets_go_out_and_come_in_as_files() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let told = Arc::new(std::sync::Mutex::new(vec![]));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(Filed(SimulatedPedal::new(), told.clone()))),
        Favorites::load(None),
        Some(models),
        None,
        no_website(),
        no_storage(),
        None,
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let one = asked(address, "GET /presets/0", b"").await;
    assert!(one.contains("content-disposition: attachment"), "{one}");
    assert!(one.contains("cache-control: no-store"), "{one}");
    let preset: Value = serde_json::from_str(body_of(&one)).unwrap();
    assert_eq!(preset["data"]["meta"]["name"], "Full Rig");
    for (path, words) in [
        ("/presets/1", "nothing in that slot"),
        ("/presets/200", "no such slot"),
    ] {
        let answer = asked(address, &format!("GET {path}"), b"").await;
        assert!(
            answer.starts_with("HTTP/1.0 409") && answer.contains(words),
            "{answer}"
        );
    }
    let setlist = asked(address, "GET /setlist", b"").await;
    let setlist = body_of(&setlist).trim_start().as_bytes().to_vec();

    let (mut phone, _) = Phone::join(address).await;
    let opened = asked(address, "POST /files", body_of(&one).as_bytes()).await;
    let opened: Value = serde_json::from_str(body_of(&opened)).unwrap();
    assert_eq!(
        (&opened["is_setlist"], &opened["presets"][0]["is_exact"]),
        (&json!(false), &json!(true))
    );
    let import = |file: &Value, preset: Value, slot: Value| {
        let mut command = json!({"type": "import", "file": file});
        command["preset"] = preset;
        command["slot"] = slot;
        command
    };
    phone.send(import(&opened["id"], json!(0), json!(9))).await;

    let all = asked(address, "POST /files", &setlist).await;
    let all: Value = serde_json::from_str(body_of(&all)).unwrap();
    assert_eq!(all["presets"].as_array().unwrap().len(), 128);
    for (bad, words) in [
        (
            import(&json!(99), json!(0), json!(9)),
            "Choose the file again.",
        ),
        (
            import(&all["id"], json!(1), json!(9)),
            "That file does not have that preset.",
        ),
        (
            import(&all["id"], json!(500), json!(9)),
            "That file does not have that preset.",
        ),
        (
            import(&all["id"], json!(0), json!(null)),
            "That request was not understood.",
        ),
        (
            import(&opened["id"], json!(null), json!(null)),
            "Choose a slot for that preset.",
        ),
    ] {
        phone.send(bad).await;
        assert_eq!(phone.next("error").await["message"], words);
    }
    phone
        .send(import(&all["id"], json!(null), json!(null)))
        .await;
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while told.lock().unwrap().len() < 129 && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let told = told.lock().unwrap().clone();
    assert_eq!((told[0].0, told[0].1.as_str()), (9, "Full Rig"));
    assert_eq!(
        told[1..].iter().map(|(slot, _)| *slot).collect::<Vec<_>>(),
        (0..128).collect::<Vec<_>>()
    );

    // Only a few are kept, and the oldest goes first.
    for _ in 0..4 {
        asked(address, "POST /files", body_of(&one).as_bytes()).await;
    }
    phone.send(import(&opened["id"], json!(0), json!(9))).await;
    assert_eq!(
        phone.next("error").await["message"],
        "Choose the file again."
    );
}

#[tokio::test]
async fn files_that_are_not_welcome_are_refused() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let address = serve(SimulatedPedal::new(), Some(models), None).await;
    let status = |answer: &str| answer.split(' ').nth(1).unwrap_or_default().to_owned();
    assert_eq!(
        status(&asked(address, "POST /files", b"a cat").await),
        "422"
    );
    // Refusals come before anything sent is read. Windows can then throw away the
    // answer, so these send nothing.
    // Another website may not send any, and nothing endless is taken in.
    let foreign = "POST /files HTTP/1.0\r\nOrigin: http://evil.example\r\nX-Rest:";
    assert_eq!(status(&asked(address, foreign, b"").await), "403");
    let large = vec![b' '; 4 * 1024 * 1024 + 1];
    let answer = asked(address, "POST /files", &large).await;
    assert!(answer.is_empty() || status(&answer) == "413", "{answer}");

    // The pretend pedal has nothing to give, and says so where the file would be.
    assert!(
        asked(address, "GET /presets/0", b"")
            .await
            .contains("Only a real pedal")
    );
    let setlist = asked(address, "GET /setlist", b"").await;
    assert!(
        body_of(&setlist)
            .trim_start()
            .starts_with(r#"{"problem":"Only a real pedal"#)
    );

    let bare = server().await;
    for request in ["GET /presets/0", "GET /setlist", "POST /files"] {
        let answer = asked(bare, request, b"").await;
        assert!(answer.contains("Line 6's files"), "{request}: {answer}");
    }
    let locked = server_with(Some(Passcode::new("12345678", &"k".repeat(32)))).await;
    for request in ["GET /presets/0", "GET /setlist", "POST /files"] {
        assert_eq!(
            status(&asked(locked, request, b"").await),
            "401",
            "{request}"
        );
    }
}

#[tokio::test]
async fn device_settings_go_to_every_phone() {
    let address = server().await;
    let listed = asked(address, "GET /settings", b"").await;
    let listed: Value = serde_json::from_str(body_of(&listed)).unwrap();
    let ids: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [27, 95, 96, 129, 130, 131]);

    let (mut phone, first) = Phone::join(address).await;
    let (mut other, _) = Phone::join(address).await;
    assert_eq!(first["settings"]["130"], 8);
    phone.send(json!({"type": "read_settings"})).await;
    phone
        .send(json!({"type": "set_setting", "setting": 130, "value": 1}))
        .await;
    other.until(|state| state["settings"]["130"] == 1).await;
    phone
        .send(json!({"type": "set_setting", "setting": 130, "value": 10}))
        .await;
    assert_eq!(
        phone.next("error").await["message"],
        "The pedal has no such setting."
    );
}

/// A short sound file with a left and a right side.
fn stereo_file() -> Vec<u8> {
    let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xbb\0\0".to_vec();
    file.extend([0, 0xee, 2, 0, 4, 0, 16, 0]);
    file.extend(b"data\x04\0\0\0\0\x40\0\xc0");
    file
}

#[tokio::test]
async fn impulse_responses_are_changed_for_every_phone() {
    let address = server().await;
    let (mut mine, hello) = Phone::join(address).await;
    let (mut other, _) = Phone::join(address).await;
    let first = hello["responses"][0].clone();
    assert_eq!(first["slot"], 0);
    mine.send(json!({"type": "read_responses"})).await;

    let opened = asked(address, "POST /responses?side=left", &stereo_file()).await;
    let opened: Value = serde_json::from_str(body_of(&opened)).unwrap();
    assert_eq!(opened["is_stereo"], true);
    let install = |files: Value| json!({"type": "install_responses", "files": files});
    let file = |slot: u8, name: &str| json!({"file": opened["id"], "slot": slot, "name": name});
    mine.send(install(json!([file(9, " Mesa ")]))).await;
    let named = |state: &Value, slot: u8| {
        let there = state["responses"].as_array().unwrap().iter();
        let mut there = there.filter(|r| r["slot"] == slot);
        there.next().map(|r| r["name"].as_str().unwrap().to_owned())
    };
    while named(&other.next("state").await, 9).as_deref() != Some("Mesa") {}

    mine.send(json!({"type": "rename_response", "slot": 9, "was": "Mesa", "name": "Orange"}))
        .await;
    while named(&other.next("state").await, 9).as_deref() != Some("Orange") {}
    mine.send(json!({"type": "delete_response", "slot": 9, "name": "Orange"}))
        .await;
    while named(&other.next("state").await, 9).is_some() {}

    // As many as there are slots, with the longest names.
    let name = "\"".repeat(35);
    let many: Vec<_> = (0..128).map(|slot| file(slot, &name)).collect();
    mine.send(install(json!(many))).await;
    let is_full = |state: &Value| state["responses"].as_array().unwrap().len() == 128;
    while !is_full(&other.next("state").await) {}

    for (bad, words) in [
        (install(json!([])), "Choose a file first."),
        (
            install(json!([file(200, "Mesa")])),
            "The pedal has no such slot for an IR.",
        ),
        (install(json!([file(1, "")])), "An IR needs a name."),
        (
            install(json!([file(1, "Mesa"), file(1, "Orange")])),
            "Two IRs cannot go in the same slot.",
        ),
        (
            install(json!([{"file": 99, "slot": 1, "name": "Mesa"}])),
            "Choose the file again.",
        ),
        (
            json!({"type": "delete_response", "slot": 0, "name": "Orange"}),
            "Another IR is in that slot now. Nothing was changed.",
        ),
    ] {
        mine.send(bad).await;
        assert_eq!(mine.next("error").await["message"], words);
    }
}

#[tokio::test]
async fn sound_files_that_are_not_welcome_are_refused() {
    let address = server().await;
    let status = |answer: &str| answer.split(' ').nth(1).unwrap_or_default().to_owned();
    let cat = asked(address, "POST /responses?side=mix", b"a cat").await;
    assert_eq!(status(&cat), "422");
    assert!(cat.contains("not a sound file"), "{cat}");
    // Both sides are each other's opposite, so nothing is left of them together.
    let silent = asked(address, "POST /responses?side=mix", &stereo_file()).await;
    assert!(silent.contains("only silence"), "{silent}");
    for path in ["/responses", "/responses?side=both"] {
        let answer = asked(address, &format!("POST {path}"), b"").await;
        assert_eq!(status(&answer), "400", "{path}");
    }
    let foreign = "POST /responses?side=left HTTP/1.0\r\nOrigin: http://evil.example\r\nX-Rest:";
    assert_eq!(status(&asked(address, foreign, b"").await), "403");
    let locked = server_with(Some(Passcode::new("12345678", &"k".repeat(32)))).await;
    let answer = asked(locked, "POST /responses?side=left", b"").await;
    assert_eq!(status(&answer), "401");
}

/// Tests never go online.
fn no_website() -> Newest {
    Newest::from(|| Err("There is no website here.".into()))
}

/// Nor does anything get copied.
fn no_storage() -> Remote {
    Remote::start(
        None,
        "/".as_ref(),
        Favorites::load(None),
        Sounds::default(),
        Access::default,
        || (),
        Calm::default(),
    )
}

#[tokio::test]
async fn remote_storage_is_chosen_from_our_own_page() {
    let address = server().await;
    let status = |answer: &str| -> Value { serde_json::from_str(body_of(answer)).unwrap() };
    let before = status(&asked(address, "GET /remote", b"").await);
    assert_eq!(
        (&before["enabled"], &before["has_keys"]),
        (&json!(false), &json!(false))
    );
    let wanted: &[u8] =
        br#"{"enabled":true,"bucket":"arn:aws:s3:::mine","region":"eu-west-1","folder":""}"#;
    let kind = "Content-Type: application/json";
    let foreign = format!("POST /remote HTTP/1.0\r\n{kind}\r\nOrigin: http://evil.example\r\nX:");
    let copy = "POST /remote/copy HTTP/1.0\r\nOrigin: http://evil.example\r\nX:";
    let restore = "POST /remote/restore HTTP/1.0\r\nOrigin: http://evil.example\r\nX:";
    let keys = format!("POST /remote/keys HTTP/1.0\r\n{kind}\r\nX:");
    let key = br#"{"id":"AKID","secret":"a-long-secret"}"#;
    let foreign_key = keys.replace("\r\nX:", "\r\nOrigin: http://evil.example\r\nX:");
    let answer = asked(address, &foreign_key, key).await;
    assert!(answer.contains(" 403 Forbidden"), "{answer}");
    let answer = asked(address, &keys, key).await;
    assert!(
        answer.contains(" 422 ") && !answer.contains("a-long-secret"),
        "{answer}"
    );
    // One that hangs up without reading what it was sent can lose its answer.
    let nothing: &[u8] = b"";
    for (request, body) in [
        (foreign.as_str(), wanted),
        (copy, nothing),
        (restore, nothing),
    ] {
        let answer = asked(address, request, body).await;
        assert!(answer.contains(" 403 Forbidden"), "{answer}");
    }
    let ours = format!("POST /remote HTTP/1.0\r\n{kind}\r\nX:");
    let chosen = status(&asked(address, &ours, wanted).await);
    assert_eq!(
        (&chosen["bucket"], &chosen["can_copy"]),
        (&json!("mine"), &json!(false))
    );
    let bad = br#"{"enabled":true,"bucket":"M","region":"eu-west-1","folder":""}"#;
    let answer = asked(address, &ours, bad).await;
    assert!(
        answer.contains(" 422 ") && answer.contains("bucket's name"),
        "{answer}"
    );
    let answer = asked(address, "POST /remote/restore", b"").await;
    assert!(
        answer.contains(" 422 ") && answer.contains("pretend pedal"),
        "{answer}"
    );
    let answer = asked(address, "POST /remote/copy", b"").await;
    assert_eq!(status(&answer)["bucket"], "mine");
}

#[tokio::test]
async fn new_firmware_is_looked_up_once_for_everyone() {
    static LOOKED: AtomicUsize = AtomicUsize::new(0);
    let newest = Newest::from(|| {
        LOOKED.fetch_add(1, Ordering::Relaxed);
        Ok(
            "<div class=\"release-details\"><b>Version 3.90.0</b><b>Released 2/3/27</b>\
            <b>HX Stomp XL</b></div>"
                .into(),
        )
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(None),
        None,
        None,
        newest,
        no_storage(),
        None,
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (one, other) = tokio::join!(
        asked(address, "GET /firmware", b""),
        asked(address, "GET /firmware", b"")
    );
    for answer in [one, other] {
        let release: Value = serde_json::from_str(body_of(&answer)).unwrap();
        let wanted = json!({"version": "3.90.0", "released": "2027-02-03"});
        assert_eq!(release, wanted);
    }
    assert_eq!(LOOKED.load(Ordering::Relaxed), 1);

    let offline = asked(server().await, "GET /firmware", b"").await;
    assert_eq!(
        body_of(&offline),
        r#"{"problem":"There is no website here."}"#
    );
    let locked = server_with(Some(Passcode::new("12345678", &"k".repeat(32)))).await;
    let refused = asked(locked, "GET /firmware", b"").await;
    assert!(refused.starts_with("HTTP/1.0 401"), "{refused}");

    // Neither a page that changed nor a mistake in here stops the server.
    let changed = Newest::from(|| Ok("Sorry".into())).look().await;
    assert!(changed.unwrap_err().contains("has changed"));
    let broken = Newest::from(|| panic!("on purpose")).look().await;
    assert!(broken.unwrap_err().contains("failed"));
}

#[tokio::test]
async fn an_amp_keeps_the_knobs_that_both_have() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let amp = |name: &str| {
        let found = models.list().iter().find(|m| m.name == name).unwrap();
        found.choices[0].model
    };
    let pedal = SimulatedPedal::with_models(models.clone());
    let address = serve_with(pedal, Some(models.clone()), None, None).await;
    let (mut phone, state) = Phone::join(address).await;
    let spot = &state["spots"][0]["id"];
    let block = |m: &Value| {
        let mut blocks = m["blocks"].as_array().unwrap().iter();
        blocks.find(|b| b["id"] == *spot).cloned()
    };
    let is_named =
        |m: &Value, name: &str| m["type"] == "state" && block(m).is_some_and(|b| b["name"] == name);
    let drive = |m: &Value| block(m).unwrap()["params"][0].clone();
    phone
        .send(json!({
            "type": "add_block", "epoch": state["epoch"], "spot": spot, "model": amp("Brit Plexi Nrm")
        }))
        .await;
    let state = phone.until(|m| is_named(m, "Brit Plexi Nrm")).await;
    assert_eq!(drive(&state)["name"], "Drive");
    let start = drive(&state)["value"].clone();
    phone
        .send(json!({
            "type": "set_param", "epoch": state["epoch"], "block": spot,
            "param": drive(&state)["id"], "value": 0.125
        }))
        .await;
    let state = phone
        .until(|m| is_named(m, "Brit Plexi Nrm") && drive(m)["value"] == 0.125)
        .await;
    let change = |epoch: &Value, name: &str, keep: bool| {
        json!({
            "type": "change_block", "epoch": epoch, "block": spot, "model": amp(name), "keep": keep
        })
    };
    phone
        .send(change(&state["epoch"], "US Double Nrm", true))
        .await;
    let state = phone.until(|m| is_named(m, "US Double Nrm")).await;
    assert_eq!(drive(&state)["value"], 0.125);
    phone
        .send(change(&state["epoch"], "Brit Plexi Nrm", false))
        .await;
    let state = phone.until(|m| is_named(m, "Brit Plexi Nrm")).await;
    assert_eq!(drive(&state)["value"], start, "it starts with its own");
    // Both together are one change.
    phone
        .send(json!({"type": "undo", "epoch": state["epoch"]}))
        .await;
    let state = phone.until(|m| is_named(m, "US Double Nrm")).await;
    phone
        .send(json!({"type": "undo", "epoch": state["epoch"]}))
        .await;
    let state = phone.until(|m| is_named(m, "Brit Plexi Nrm")).await;
    assert_eq!(drive(&state)["value"], 0.125);
}

#[tokio::test]
async fn stepping_through_amps_keeps_the_first_ones_knobs_and_is_one_change() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let amp = |name: &str| {
        let found = models.list().iter().find(|m| m.name == name).unwrap();
        found.choices[0].model
    };
    let pedal = SimulatedPedal::with_models(models.clone());
    let address = serve_with(pedal, Some(models.clone()), None, None).await;
    let (mut phone, state) = Phone::join(address).await;
    let first = state["blocks"].as_array().unwrap().iter();
    let first = first.clone().find(|b| b["category"] == "amp").unwrap();
    let id = first["id"].clone();
    let block = |m: &Value| {
        let mut blocks = m["blocks"].as_array().unwrap().iter();
        blocks.find(|b| b["id"] == id).unwrap().clone()
    };
    let knobs = |b: &Value| {
        let params = b["params"].as_array().unwrap().iter();
        params
            .map(|p| (p["name"].to_string(), p["value"].clone()))
            .collect::<std::collections::HashMap<_, _>>()
    };
    let wanted = knobs(first);
    let mut epoch = state["epoch"].clone();
    for name in ["Brit Plexi Nrm", "US Double Nrm", "Brit 2204"] {
        phone
            .send(json!({
                "type": "change_block", "epoch": epoch, "block": id, "model": amp(name),
                "keep": true, "step": true
            }))
            .await;
        let state = phone
            .until(|m| m["type"] == "state" && block(m)["name"] == name)
            .await;
        epoch = state["epoch"].clone();
        for (knob, value) in knobs(&block(&state)) {
            if ["\"Drive\"", "\"Bass\""].contains(&knob.as_str()) {
                assert_eq!(Some(&value), wanted.get(&knob), "{knob} of {name}");
            }
            // It would be far too loud where a Fender has it.
            if knob == "\"Master\"" {
                let own = models.new_block(amp(name)).params;
                let own = own.iter().find(|p| p.name == "Master").unwrap();
                let value = value.as_f64().unwrap() as f32;
                assert_eq!(value, own.value, "Master of {name}");
            }
        }
    }
    phone.send(json!({"type": "undo", "epoch": epoch})).await;
    let state = phone
        .until(|m| m["type"] == "state" && block(m)["name"] == first["name"])
        .await;
    assert_eq!(knobs(&block(&state)), wanted);
    assert_eq!(state["can_undo"], false, "it was one change");

    // Another snapshot is chosen meanwhile. It stays, though the first amp comes back.
    let step = |epoch: &Value, name: &str| {
        json!({
            "type": "change_block", "epoch": epoch, "block": id, "model": amp(name), "keep": true, "step": true
        })
    };
    phone.send(step(&state["epoch"], "Brit 2204")).await;
    let state = phone
        .until(|m| m["type"] == "state" && block(m)["name"] == "Brit 2204")
        .await;
    let other = if state["snapshot"] == 2 { 1 } else { 2 };
    phone
        .send(json!({"type": "select_snapshot", "epoch": state["epoch"], "index": other}))
        .await;
    let state = phone
        .until(|m| m["type"] == "state" && m["snapshot"] == other)
        .await;
    let name = first["name"].as_str().unwrap();
    phone.send(step(&state["epoch"], name)).await;
    let state = phone
        .until(|m| m["type"] == "state" && block(m)["name"] == name)
        .await;
    assert_eq!(state["snapshot"], other);
    assert_eq!(state["can_undo"], false);
}

#[tokio::test]
async fn a_block_is_added_before_another() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let model = models.list().iter().find(|m| m.name == "Scream 808");
    let model = model.unwrap().choices[0].model;
    let pedal = SimulatedPedal::with_models(models.clone());
    let address = serve_with(pedal, Some(models.clone()), None, None).await;
    let (mut phone, state) = Phone::join(address).await;
    let names = |m: &Value| -> Vec<Value> {
        let mut blocks = m["blocks"].as_array().unwrap().clone();
        blocks.sort_by_key(|b| b["position"].as_u64());
        blocks.iter().map(|b| b["name"].clone()).collect()
    };
    let before = names(&state);
    let ends = |place: &Value| {
        json!({
            "type": "add_block", "epoch": state["epoch"], "spot": state["spots"][0]["id"],
            "model": model, "before": place
        })
    };
    phone.send(ends(&state["blocks"][0]["id"])).await;
    let now = phone
        .until(|m| m["type"] == "state" && names(m).len() == before.len() + 1)
        .await;
    assert_eq!(names(&now)[0], "Scream 808");
    assert_eq!(names(&now)[1..], before);
    phone
        .send(json!({"type": "undo", "epoch": now["epoch"]}))
        .await;
    let state = phone
        .until(|m| m["type"] == "state" && names(m) == before)
        .await;

    // With no such place it stays at the end.
    let spot = &state["spots"][0]["id"];
    phone
        .send(json!({
            "type": "add_block", "epoch": state["epoch"], "spot": spot, "model": model, "before": 999
        }))
        .await;
    let now = phone
        .until(|m| m["type"] == "state" && names(m).len() == before.len() + 1)
        .await;
    assert_eq!(names(&now).last().unwrap(), "Scream 808");
}

#[tokio::test]
async fn notes_reach_every_phone_and_go_with_what_is_deleted() {
    let address = server().await;
    let (mut mine, _) = Phone::join(address).await;
    let (mut other, _) = Phone::join(address).await;
    let note = |index: u8, note: &str| json!({"type": "set_note", "index": index, "note": note});
    mine.send(note(0, "Neck pickup")).await;
    other
        .until(|m| m["notes"] == json!({"0": "Neck pickup"}))
        .await;
    let late = json!({"type": "set_note", "index": 0, "note": "Capo 2", "was": ""});
    other.send(late).await;
    let error = other.next("error").await;
    let words = error["message"].as_str().unwrap();
    assert!(words.starts_with("Somebody else just changed"), "{words}");
    mine.send(note(0, &"a".repeat(201))).await;
    let error = mine.next("error").await;
    assert_eq!(error["message"], "A note has at most 200 characters.");
    let delete = json!({
        "type": "delete_preset", "index": 0, "name": "Glass Morning", "discard": true
    });
    mine.send(delete).await;
    other
        .until(|m| m["type"] == "notes" && m["notes"] == json!({}))
        .await;
}

#[tokio::test]
async fn a_block_is_kept_once_and_forgotten() {
    let (mut phone, state) = Phone::join(server().await).await;
    let block = &state["blocks"][0];
    let knob = &block["params"][0];
    let low = &knob["min"];
    let knobs = json!([
        {"id": knob["id"], "name": knob["name"], "value": low},
        {"id": 999, "name": "Nothing", "value": 1.0},
    ]);
    let kept = json!({
        "name": "Mine", "gear": block["name"], "category": block["category"], "cab": null, "knobs": knobs
    });
    let keep = json!({"type": "keep_block", "block": kept});
    phone.send(keep.clone()).await;
    let list = phone
        .until(|m| m["type"] == "kept_blocks" && m["blocks"] != json!([]))
        .await;
    assert_eq!(list["blocks"][0]["name"], "Mine");
    phone.send(keep).await;
    let error = phone.next("error").await;
    assert!(error["message"].as_str().unwrap().contains("already"));
    phone
        .send(json!({"type": "forget_block", "name": "Mine"}))
        .await;
    phone
        .until(|m| m["type"] == "kept_blocks" && m["blocks"] == json!([]))
        .await;
}

#[tokio::test]
async fn a_set_list_is_the_same_on_every_phone_and_follows_its_presets() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let favorites = Favorites::load(None);
    let along = favorites.clone();
    let app = web::router(
        Engine::start_with(Box::new(SimulatedPedal::new()), move |going| {
            along.follow(going).unwrap();
        }),
        favorites,
        None,
        None,
        no_website(),
        no_storage(),
        None,
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (mut mine, _) = Phone::join(address).await;
    let (mut other, _) = Phone::join(address).await;
    mine.send(json!({"type": "add_setlist", "name": "Friday"}))
        .await;
    let news = other
        .until(|m| m["type"] == "setlists" && m["setlists"] != json!([]))
        .await;
    let id = &news["setlists"][0]["id"];
    mine.send(json!({"type": "add_song", "setlist": id, "name": "Encore", "preset": 2}))
        .await;
    let has_song_in = |slot: u8| {
        move |m: &Value| m["type"] == "setlists" && m["setlists"][0]["songs"][0]["preset"] == slot
    };
    other.until(has_song_in(2)).await;
    mine.send(json!({"type": "add_setlist", "name": "Friday"}))
        .await;
    let error = mine.next("error").await;
    assert!(error["message"].as_str().unwrap().contains("already"));

    let going = json!({
        "type": "move_preset", "from": 2, "to": 5, "swap": true, "name": "Two Amps", "discard": true
    });
    mine.send(going).await;
    other.until(has_song_in(5)).await;
}

#[tokio::test]
async fn the_presets_with_a_model_are_found() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    let models = Arc::new(firewalker::models::Models::load(&folder).unwrap());
    let pedal = SimulatedPedal::with_models(models.clone());
    let inside = pedal.inside();
    let wanted = &inside[0].as_ref().unwrap()[0].name;
    let model = models.list().iter().find(|m| &m.name == wanted).unwrap();
    let slots: Vec<usize> = (0..inside.len())
        .filter(|&i| inside[i].iter().flatten().any(|gear| &gear.name == wanted))
        .collect();
    let address = serve_with(pedal, Some(models.clone()), None, None).await;
    let path = format!("/models/{}/presets", model.id);
    let found: Value = serde_json::from_slice(&fetch(address, &path).await.1).unwrap();
    assert_eq!(found, json!({"slots": slots, "unknown": 0}));
    let (head, _) = fetch(address, "/models/nothing/presets").await;
    assert!(head.starts_with("http/1.1 404"));
}

#[tokio::test]
async fn the_wifi_is_changed_from_the_app_and_not_from_other_websites() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(None),
        None,
        None,
        no_website(),
        no_storage(),
        None,
    );
    let with = web::with_wifi(app.clone(), Wifi::pretend());
    tokio::spawn(web::serve(listener, with, Limits::default()));
    let now = async |address| {
        let answer: Value = serde_json::from_slice(&fetch(address, "/wifi").await.1).unwrap();
        answer["now"].clone()
    };
    let wish = async |address, more: &str| {
        let more = format!("Content-Type: application/json\r\n{more}");
        let answer = asked_with(address, "POST /wifi", &more, br#"{"to":"own"}"#).await;
        answer.split(' ').nth(1).unwrap().to_owned()
    };
    assert_eq!(now(address).await, "home");
    let foreign = "Origin: http://evil.example\r\n";
    assert_eq!(wish(address, foreign).await, "403");
    assert_eq!(now(address).await, "home");
    assert_eq!(wish(address, "").await, "204");
    assert_eq!(now(address).await, "own");
    // A computer that cannot do it says so.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(web::serve(listener, app, Limits::default()));
    assert_eq!(now(address).await, Value::Null);
    assert_eq!(wish(address, "").await, "422");
}

#[tokio::test]
async fn phones_hear_of_damaged_files_until_one_says_that_it_was_seen() {
    let folder = std::env::temp_dir().join(format!("firewalker-damaged-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let stars = folder.join("favorites.json");
    std::fs::write(&stars, "").unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(Some(stars)),
        None,
        None,
        no_website(),
        no_storage(),
        None,
    );
    let serve = async |may_change| {
        let home = Home {
            folder: folder.clone(),
            may_change,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = web::with_home(app.clone(), home);
        tokio::spawn(web::serve(listener, app, Limits::default()));
        address
    };
    let told = async |address| -> Value {
        serde_json::from_slice(&fetch(address, "/damaged").await.1).unwrap()
    };
    let seen = async |address, more| {
        let answer = asked_with(address, "POST /damaged", more, b"").await;
        answer.split(' ').nth(1).unwrap().to_owned()
    };
    let (only_looks, address) = (serve(false).await, serve(true).await);
    assert_eq!(told(address).await, json!(["favorites.json"]));
    assert_eq!(seen(only_looks, "").await, "403");
    let foreign = "Origin: http://evil.example\r\n";
    assert_eq!(seen(address, foreign).await, "403");
    assert_eq!(told(address).await, json!(["favorites.json"]));
    assert_eq!(seen(address, "").await, "204");
    assert_eq!(told(address).await, json!([]));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[tokio::test]
async fn an_update_is_only_wished_for_and_not_by_other_websites() {
    let folder = std::env::temp_dir().join(format!("firewalker-update-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let places = Places {
        helper: folder.join("update.py"),
        told: folder.clone(),
        wish: folder.join("wish"),
    };
    let engine = Engine::start(Box::new(SimulatedPedal::new()));
    // The same pedal, except that something is being copied when the test says so.
    let mut at_work = engine.clone();
    let quiet = at_work.told();
    assert!(quiet.get("backups").is_some(), "where the app finds it");
    let (say, heard) = tokio::sync::watch::channel(Arc::<str>::from(quiet.to_string()));
    at_work.state = heard;
    let looked = Arc::new(AtomicUsize::new(0));
    let count = looked.clone();
    let releases = Releases::from(at_work, places.clone(), move || {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(json!({"tag_name": "v99.0.0", "body": "- Better"}).to_string())
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let stars = Favorites::load(None);
    let app = web::router(engine, stars, None, None, no_website(), no_storage(), None);
    let app = web::with_releases(app, releases);
    tokio::spawn(web::serve(listener, app, Limits::default()));
    let status =
        async || -> Value { serde_json::from_slice(&fetch(address, "/update").await.1).unwrap() };
    let wish = async |more: &str, wish: Value| {
        let more = format!("Content-Type: application/json\r\n{more}");
        asked_with(address, "POST /update", &more, wish.to_string().as_bytes()).await
    };
    let install = |version: &str| json!({"to": "install", "version": version});

    // Without the helper nothing can be done, but a newer version is still told.
    assert_eq!(status().await["can_install"], false);
    assert!(wish("", json!({"to": "look"})).await.contains(" 204"));
    let newest = status().await["newest"].clone();
    assert_eq!(
        (&newest["version"], &newest["is_newer"]),
        (&json!("99.0.0"), &json!(true))
    );
    assert!(wish("", json!({"to": "check"})).await.contains(" 422"));

    std::fs::write(&places.helper, "").unwrap();
    assert_eq!(status().await["can_install"], true);
    assert!(
        wish("Origin: http://evil.example\r\n", install("99.0.0"))
            .await
            .contains(" 403")
    );
    for wrong in ["1.0.0", "99.0.0\ncheck", "../99.0.0"] {
        assert!(wish("", install(wrong)).await.contains(" 422"), "{wrong}");
    }
    for doing in ["running", "restoring"] {
        let mut busy = quiet.clone();
        busy["backups"] = json!({ doing: 40 });
        say.send(busy.to_string().into()).unwrap();
        let answer = wish("", install("99.0.0")).await;
        assert!(answer.contains("being copied"), "{doing}: {answer}");
    }
    say.send(quiet.to_string().into()).unwrap();
    assert!(!places.wish.exists());
    assert!(wish("", install("99.0.0")).await.contains(" 204"));
    assert_eq!(
        std::fs::read_to_string(&places.wish).unwrap(),
        "update 99.0.0\n"
    );
    // Another wish does not take its place.
    assert!(
        wish("", json!({"to": "check"}))
            .await
            .contains("still busy")
    );
    std::fs::remove_file(&places.wish).unwrap();
    assert!(wish("", json!({"to": "check"})).await.contains(" 204"));
    assert_eq!(std::fs::read_to_string(&places.wish).unwrap(), "check\n");
    std::fs::remove_file(&places.wish).unwrap();
    assert_eq!(looked.load(Ordering::Relaxed), 1, "GitHub is asked once");

    // One at a time, unless it was cut off long ago.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    std::fs::write(folder.join("check"), json!({"at": now}).to_string()).unwrap();
    assert!(wish("", json!({"to": "check"})).await.contains("just now"));
    let work = |at: u64| json!({"state": "working", "version": "99.0.0", "at": at}).to_string();
    std::fs::write(folder.join("status"), work(now)).unwrap();
    assert!(
        wish("", install("99.0.0"))
            .await
            .contains("being installed")
    );
    let failed = json!({"state": "failed", "words": "It did not start.", "at": now}).to_string();
    std::fs::write(folder.join("status"), failed).unwrap();
    assert!(wish("", install("99.0.0")).await.contains("only just"));
    // The clock was ahead when it wrote these, and is right again.
    let ahead = json!({"state": "done", "version": "99.0.0", "at": now + 7200}).to_string();
    for name in ["status", "check"] {
        std::fs::write(folder.join(name), &ahead).unwrap();
    }
    for wanted in [json!({"to": "check"}), install("99.0.0")] {
        let answer = wish("", wanted).await;
        assert!(answer.contains(" 204"), "{answer}");
        std::fs::remove_file(&places.wish).unwrap();
    }
    std::fs::write(folder.join("status"), work(now - 7200)).unwrap();
    assert_eq!(status().await["work"]["state"], "failed");
    assert!(wish("", install("99.0.0")).await.contains(" 204"));
    std::fs::remove_dir_all(folder).unwrap();
}

/// Where the tuner is, on a server of its own with a string that nobody plays.
async fn open_tuner() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(None),
        None,
        None,
        no_website(),
        no_storage(),
        None,
    );
    let app = web::with_tuner(app, Tuner::pretend(true));
    tokio::spawn(web::serve(listener, app, Limits::default()));
    format!("ws://{address}/tuner")
}

#[tokio::test]
async fn phones_hear_the_same_string_and_other_websites_do_not() {
    let place = open_tuner().await;
    for _ in 0..2 {
        let (socket, _) = tokio_tungstenite::connect_async(&place).await.unwrap();
        let low_e = |m: &Value| {
            m["hz"]
                .as_f64()
                .is_some_and(|hz| (81.0..83.0).contains(&hz))
        };
        Phone(socket).until(low_e).await;
    }
    // One of them mutes it, and the other one is told. Those from before could still be leaving, which ends a mute.
    let place = open_tuner().await;
    let connect = async || Phone(tokio_tungstenite::connect_async(&place).await.unwrap().0);
    let (mut one, mut other) = (connect().await, connect().await);
    one.send(json!({"mute": true})).await;
    other.until(|m| m["mute"] == "on").await;
    other.send(json!({"mute": false})).await;
    one.until(|m| m["mute"] == "off" && m["hz"].is_null()).await;
    // Whoever leaves is heard again, even if another one stays.
    one.send(json!({"mute": true})).await;
    other.until(|m| m["mute"] == "on").await;
    drop(one);
    other.until(|m| m["mute"] == "off").await;
    // So is one that goes without a word, but not at once: Wi-Fi can be slow for a moment.
    let mut lost = connect().await;
    lost.send(json!({"mute": true})).await;
    other.until(|m| m["mute"] == "on").await;
    let since = std::time::Instant::now();
    // After about five seconds. A busy computer can need more.
    other.until_within(20, |m| m["mute"] == "off").await;
    assert!(since.elapsed().as_secs() >= 2);
    drop(lost);
    let mut foreign = place.into_client_request().unwrap();
    let origin = "http://evil.example".parse().unwrap();
    foreign.headers_mut().insert("origin", origin);
    match tokio_tungstenite::connect_async(foreign).await {
        Err(tungstenite::Error::Http(response)) => assert_eq!(response.status(), 403),
        other => panic!("it was let in: {other:?}"),
    }
}

/// A WAV file of silence, with 8000 samples a second.
fn silence(seconds: u32) -> Vec<u8> {
    let size = seconds * 16_000;
    let mut file = b"RIFF".to_vec();
    file.extend((size + 36).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(8_000_u32.to_le_bytes());
    file.extend(16_000_u32.to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend(size.to_le_bytes());
    file.resize(44 + size as usize, 0);
    file
}

/// Send the last piece of a song, and ask again while it is checked, as the app does.
async fn last_piece(address: SocketAddr, request: &str, piece: &[u8]) -> String {
    for _ in 0..60 {
        let answer = asked(address, request, piece).await;
        if !answer.contains("is_checking") {
            return answer;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("still checking");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_is_sent_in_pieces_and_played() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(None),
        None,
        None,
        no_website(),
        no_storage(),
        None,
    );
    let tuner = Tuner::pretend(true);
    let tracks = Tracks::pretend(
        tuner.turn(),
        true,
        Some(env!("CARGO_BIN_EXE_firewalker").into()),
    )
    .unwrap();
    let app = web::with_tracks(web::with_tuner(app, tuner), tracks.clone());
    tokio::spawn(web::serve(listener, app, Limits::default()));
    let mut phone = Phone(
        tokio_tungstenite::connect_async(format!("ws://{address}/live"))
            .await
            .unwrap()
            .0,
    );
    phone
        .until(|m| m["type"] == "tracks" && m["tracks"] == json!([]))
        .await;

    // Not from another website.
    let song = silence(80);
    let about = json!({ "name": "Blues", "size": song.len() }).to_string();
    let own = "Content-Type: application/json\r\n";
    let foreign = format!("{own}Origin: http://evil.example\r\n");
    let refused = asked_with(address, "POST /tracks", &foreign, about.as_bytes()).await;
    assert!(refused.contains(" 403 "), "{refused}");
    let foreign = "Origin: http://evil.example\r\n";
    // With nothing in it, as a refusal can get lost when it comes before the rest was read.
    let refused = asked_with(address, "POST /tracks/00/0", foreign, b"").await;
    assert!(refused.contains(" 403 "), "{refused}");

    let answer = asked_with(address, "POST /tracks", own, about.as_bytes()).await;
    let answer: Value = serde_json::from_str(body_of(&answer)).unwrap();
    let id = answer["id"].as_str().unwrap().to_string();
    let piece = 1024 * 1024;
    let all = asked(address, &format!("POST /tracks/{id}/0"), &song).await;
    // It can hang up before it has all of it, and then there is no answer.
    assert!(!all.contains(" 200 "), "not all at once: {all}");
    let first = asked(address, &format!("POST /tracks/{id}/0"), &song[..piece]).await;
    assert_eq!(body_of(&first), format!(r#"{{"at":{piece}}}"#));
    let place = format!("POST /tracks/{id}/{piece}");
    let last = last_piece(address, &place, &song[piece..]).await;
    assert_eq!(body_of(&last), r#"{"is_done":true}"#);
    phone
        .until(|m| m["tracks"][0]["name"] == "Blues" && m["tracks"][0]["seconds"] == 80.0)
        .await;
    let gone = asked(address, "POST /tracks/../passcode.txt/0", b"x").await;
    assert!(!gone.contains(" 200 "), "{gone}");

    // One that ends whatever reads it, and an ordinary one that is no song. The server goes on.
    let mut trap = vec![];
    for _ in 0..5000_u32 {
        let mut chapter = b"CHAP".to_vec();
        chapter.extend((trap.len() as u32 + 18).to_be_bytes());
        chapter.extend([0; 2]);
        chapter.extend(b"a\0");
        chapter.extend([0; 16]);
        chapter.extend(&trap);
        trap = chapter;
    }
    let size = trap.len();
    let size = [21, 14, 7, 0].map(|bits| (size >> bits & 0x7f) as u8);
    let trap = [b"ID3\x03\0\0".as_slice(), &size, &trap, &[0; 2000]].concat();
    for file in [trap, b"Dear diary".to_vec()] {
        let about = json!({ "name": "Odd", "size": file.len() }).to_string();
        let answer = asked_with(address, "POST /tracks", own, about.as_bytes()).await;
        let answer: Value = serde_json::from_str(body_of(&answer)).unwrap();
        let place = format!("POST /tracks/{}/0", answer["id"].as_str().unwrap());
        for _ in 0..2 {
            let refused = last_piece(address, &place, &file).await;
            assert!(refused.contains("not a song"), "{refused}");
        }
    }

    // It is for a preset, until that is deleted.
    let sound = |preset: u8| json!({"type": "set_track_preset", "id": id, "preset": preset});
    phone.send(sound(128)).await;
    let error = phone.next("error").await;
    assert_eq!(error["message"], "There is no such preset.");
    phone.send(sound(1)).await;
    phone.until(|m| m["tracks"][0]["preset"] == 1).await;
    let delete = json!({"type": "delete_preset", "index": 1, "name": "Brick House"});
    phone.send(delete).await;
    phone
        .until(|m| m["type"] == "tracks" && m["tracks"][0]["preset"].is_null())
        .await;

    phone.send(json!({"type": "play_track", "id": id})).await;
    phone
        .until(|m| m["type"] == "player" && m["at"].as_f64() > Some(0.5))
        .await;
    // Somebody opens the tuner on another phone.
    let place = format!("ws://{address}/tuner");
    let (tuner, _) = tokio_tungstenite::connect_async(&place).await.unwrap();
    phone
        .until(|m| m["type"] == "player" && m["playing"] == false)
        .await;
    Phone(tuner).until(|m| m["hz"].is_number()).await;
    phone
        .send(json!({"type": "play_track", "id": "none"}))
        .await;
    phone.until(|m| m["type"] == "error").await;
    tokio::task::spawn_blocking(move || tracks.stop())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idea_is_recorded_and_both_of_its_sounds_can_be_fetched() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = web::router(
        Engine::start(Box::new(SimulatedPedal::new())),
        Favorites::load(None),
        None,
        None,
        no_website(),
        no_storage(),
        None,
    );
    let tuner = Tuner::pretend(true);
    let tracks = Tracks::pretend(tuner.turn(), true, None).unwrap();
    let ideas = Ideas::pretend(tuner.turn(), tracks.clone()).unwrap();
    let app = web::with_tracks(web::with_tuner(app, tuner), tracks.clone());
    let app = web::with_ideas(app, ideas.clone());
    tokio::spawn(web::serve(listener, app, Limits::default()));
    let socket = tokio_tungstenite::connect_async(format!("ws://{address}/live"));
    let mut phone = Phone(socket.await.unwrap().0);
    phone
        .until(|m| m["type"] == "ideas" && m["ideas"] == json!([]))
        .await;
    let record = json!({"type": "record_idea", "preset": "01A Green Push"});
    phone.send(record).await;
    phone
        .until(|m| m["type"] == "recorder" && m["seconds"] == 1)
        .await;
    // A phone that does not want to end it is refused, and then it goes on.
    let polite = format!("ws://{address}/tuner?unless_recording=true");
    let refused = tokio_tungstenite::connect_async(&polite).await;
    assert!(refused.unwrap_err().to_string().contains("409"));
    phone
        .until(|m| m["type"] == "recorder" && m["seconds"].as_u64() >= Some(2))
        .await;
    phone.send(json!({"type": "stop_recording"})).await;
    let list = phone
        .until(|m| m["type"] == "ideas" && m["ideas"][0]["seconds"].as_f64() >= Some(1.0))
        .await;
    let id = list["ideas"][0]["id"].as_str().unwrap();
    phone
        .until(|m| m["type"] == "recorder" && m["is_on"] == false)
        .await;
    tokio_tungstenite::connect_async(&polite).await.unwrap();
    for which in ["sound", "guitar"] {
        let file = asked(address, &format!("GET /ideas/{id}/{which}"), b"").await;
        assert!(file.contains(" 200 ") && file.contains("RIFF"), "{which}");
        assert!(file.contains("attachment") && file.contains("no-store"));
    }
    for gone in [format!("{id}/list"), "0000000000000000/sound".into()] {
        let refused = asked(address, &format!("GET /ideas/{gone}"), b"").await;
        assert!(!refused.contains(" 200 "), "{gone}");
    }
    tokio::task::spawn_blocking(move || (ideas.stop(), tracks.stop()))
        .await
        .unwrap();
}
