//! Serves the phone app and its live connection.

use std::borrow::{Borrow, Cow};
use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Extension, Json, Router};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use hyper_util::service::TowerToHyperService;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};

use crate::backup::limit::Limit;
use crate::backup::{self, Library};
use crate::connections::{Limits, Seats, Watched};
use crate::device::{Compared, Gear};
use crate::engine::{Command, Engine};
use crate::exchange::{self, Files, Import, Install};
use crate::favorites::Favorites;
use crate::firmware::Newest;
use crate::ideas::{self, Ideas};
use crate::keeping::Home;
use crate::kept_blocks::KeptBlock;
use crate::models::Models;
use crate::new_blocks::NewBlocks;
use crate::offline_edits;
use crate::passcode::{Guess, Passcode};
use crate::pedal::known;
use crate::ready::{self, Ready};
use crate::releases::Releases;
use crate::remote::{self, Remote};
use crate::settings::SHOWN;
use crate::sim::Placeholder;
use crate::tracks::{self, Order, Tracks};
use crate::tuner::Tuner;
use crate::usage::Usage;
use crate::wifi::Wifi;

/// How often the phone hears from us, so it can tell a quiet link from a dead one.
const TICK: Duration = Duration::from_secs(1);
/// How long a phone may say nothing before the tuner stops for it. It answers every tick, and Wi-Fi
/// can hold that up for a moment.
const GONE: Duration = Duration::from_secs(4);
/// The longest message a phone may send, in bytes. A command is far shorter.
const MAX_MESSAGE: usize = 32 * 1024;
/// How long a request may take to arrive.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
/// Far more than any passcode, in bytes.
const LONGEST_GUESS: usize = 64;
/// The most of a request or an answer held for one connection, in bytes.
const MOST_BUFFERED: usize = 64 * 1024;

/// The app loads nothing from elsewhere, and nobody else may show it in a frame. It was opened by this `host`. Older
/// browsers do not count a WebSocket to it as `'self'`.
fn csp(host: &str) -> String {
    // An address of IPv6 in brackets cannot be named there.
    let may_be_named = |c: char| c.is_ascii_alphanumeric() || ".-:".contains(c);
    let sockets = if !host.is_empty() && host.chars().all(may_be_named) {
        format!(" ws://{host} wss://{host}")
    } else {
        String::new()
    };
    format!(
        "default-src 'self'; connect-src 'self'{sockets}; \
         frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
    )
}

/// A file of the app, which is built into the program.
macro_rules! asset {
    ($type:literal, $file:literal) => {
        always(Ready::packed(
            $type,
            include_bytes!(concat!("../web/", $file)).as_slice(),
        ))
    };
}

/// Give everybody the same answer.
fn always<S: Clone + Send + Sync + 'static>(ready: Ready) -> MethodRouter<S> {
    get(move |asked: HeaderMap| async move { ready.answer(&asked) })
}

/// Everything the server answers to.
///
/// `models` brings the real amps and pedals to browse, if the user has them.
/// `library` has the backups to choose from. A pretend pedal has none.
/// `newest` knows where to look for new firmware.
/// `remote` copies what is kept here to S3.
/// With a `passcode`, other devices have to give it before they get anywhere.
pub fn router(
    engine: Engine,
    favorites: Favorites,
    models: Option<Arc<Models>>,
    library: Option<Library>,
    newest: Newest,
    remote: Remote,
    passcode: Option<Passcode>,
) -> Router {
    let list = models.as_ref().map_or(&[][..], |m| m.list());
    let photos = models.as_ref().map_or(&[][..], |m| m.photos());
    let placeholder = Placeholder::new(models.as_deref());
    let to_ask = models.clone();
    let to_find = models.clone();
    let to_open = library.clone();
    let keeping = library.clone();
    let to_browse = library.clone();
    let (to_copy, models_to_fit) = (library.clone(), models.clone());
    let models_to_read = models.clone();
    let to_show = models.clone();
    let to_dress = models.clone();
    // Somebody can have stripes of their own.
    let stripes = |theirs: &'static [u8], name: &str| {
        let mine = to_dress.as_ref().and_then(|models| models.art(name));
        always(Ready::packed(
            "image/svg+xml",
            mine.map_or(theirs.into(), Bytes::from),
        ))
    };
    let files = Files::default();
    let private = Router::new()
        .route("/photos", always(Ready::json(&photos)))
        .route("/models", always(Ready::json(&list)))
        .route(
            "/models/{id}",
            get(move |Path(id): Path<String>| async move {
                let details = to_ask.and_then(|models| models.details(&id));
                details.map(Json).ok_or(StatusCode::NOT_FOUND)
            }),
        )
        .route(
            "/models/{id}/presets",
            get(move |State(shared), Path(id)| presets_with(to_find, shared, id)),
        )
        .route(
            "/pictures/{name}",
            get(move |Path(name): Path<String>, asked: HeaderMap| picture(to_show, name, asked)),
        )
        .route(
            "/backups",
            get(move || async move {
                Json(
                    from_disk(move || library.map(|l| l.list()))
                        .await
                        .unwrap_or_default(),
                )
            }),
        )
        .route(
            "/backups/{id}",
            get(move |Path(id): Path<String>| async move {
                let found = from_disk(move || to_open.and_then(|l| l.slots(&id))).await;
                found.map(Json).ok_or(StatusCode::NOT_FOUND)
            }),
        )
        .route("/placeholder", always(Ready::json(&placeholder)))
        .route("/new-blocks", new_blocks(models.clone()))
        .route("/own-presets", own_presets(to_browse, models.clone()))
        .route("/settings", get(|| async { Json(SHOWN) }))
        .route("/firmware", get(move || newest_firmware(newest)))
        .route("/uptime", get(uptime))
        .route("/saved", get(saved))
        .route("/versions/{index}", get(versions))
        .route("/versions/{index}/{backup}", get(compared))
        .route("/tries/{number}", get(compared_try))
        .route("/live", get(live))
        .route("/tuner", get(tuner))
        .with_state(Shared {
            engine: engine.clone(),
            favorites,
            files: files.clone(),
        })
        .merge(exchange::router(engine.clone(), models_to_read, files))
        .merge(offline_edits::router(
            engine.clone(),
            models_to_fit,
            to_copy,
        ))
        .merge(most_backups(
            keeping.clone(),
            remote.clone(),
            engine.clone(),
        ))
        .merge(most_versions(keeping, engine))
        .merge(remote::router(remote))
        .merge(crate::wifi::router())
        .merge(crate::keeping::router())
        .merge(crate::releases::router())
        .merge(crate::usage::router())
        .merge(tracks::router())
        .merge(ideas::router())
        .layer(middleware::from_fn_with_state(
            passcode.clone(),
            known_phones,
        ));
    Router::new()
        .route("/", asset!("text/html; charset=utf-8", "index.html"))
        .route("/app.css", asset!("text/css; charset=utf-8", "app.css"))
        .route(
            "/app.js",
            // build.rs puts it together from web/app.
            always(Ready::packed(
                "text/javascript; charset=utf-8",
                include_bytes!(concat!(env!("OUT_DIR"), "/app.js")).as_slice(),
            )),
        )
        .route(
            "/manifest.webmanifest",
            asset!("application/manifest+json", "manifest.webmanifest"),
        )
        // Whoever got the page for Line 6's files just before the app took over asks for its script here. Nobody may
        // keep this one: that page can come back, and would then load itself again without end.
        .route(
            "/setup.js",
            get(async || {
                let kind = [
                    (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                    (header::CACHE_CONTROL, "no-store"),
                ];
                (kind, "location.reload();\n")
            }),
        )
        .route("/logo.svg", asset!("image/svg+xml", "logo.svg"))
        .route("/microphone.svg", asset!("image/svg+xml", "microphone.svg"))
        .route(
            "/stripes.svg",
            stripes(include_bytes!("../web/stripes.svg"), "stripes.svg"),
        )
        .route(
            "/stripes-yellow.svg",
            stripes(
                include_bytes!("../web/stripes-yellow.svg"),
                "stripes-yellow.svg",
            ),
        )
        .route(
            "/stripes-white.svg",
            stripes(
                include_bytes!("../web/stripes-white.svg"),
                "stripes-white.svg",
            ),
        )
        .route("/icon-180.png", asset!("image/png", "icon-180.png"))
        .route("/icon-512.png", asset!("image/png", "icon-512.png"))
        .merge(private)
        .merge(way_in(passcode))
        .layer(middleware::from_fn(guard))
}

/// What each block is like when it was just added, for an app that adds them while the server is away. Put together
/// when somebody first asks, as most never do.
fn new_blocks<S: Clone + Send + Sync + 'static>(models: Option<Arc<Models>>) -> MethodRouter<S> {
    let known: Arc<OnceLock<Ready>> = Arc::default();
    let find = move || {
        let models = models.as_ref()?;
        let ready = known.get_or_init(|| Ready::json(&NewBlocks::of(models)));
        Some(ready.clone())
    };
    get(move |asked: HeaderMap| async move {
        let found = from_disk(find).await;
        found.map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            |r| r.answer(&asked),
        )
    })
}

/// The presets in the newest backup, to look through while the pedal is away. `null` if there is none.
fn own_presets<S: Clone + Send + Sync + 'static>(
    library: Option<Library>,
    models: Option<Arc<Models>>,
) -> MethodRouter<S> {
    // Every phone asks for it, and a small computer takes a while to put it together.
    let last: Arc<Mutex<Option<(PathBuf, Ready)>>> = Arc::default();
    let find = move || {
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        let (folder, contents) = library.as_ref()?.latest()?;
        if let Some((from, ready)) = &*last
            && *from == folder
        {
            return Some(ready.clone());
        }
        let known = known(&folder, &contents, models.as_ref()?);
        let ready = Ready::json(&known);
        // A file that cannot be read may be there the next time.
        *last = known.is_whole().then(|| (folder, ready.clone()));
        Some(ready)
    };
    get(move |asked: HeaderMap| async move {
        let found = from_disk(find).await;
        found.unwrap_or_else(|| Ready::json(&())).answer(&asked)
    })
}

/// How many backups to keep.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MostBackups {
    /// `None` keeps all.
    most: Option<usize>,
}

/// The page asks how many backups are kept, and how many would go with another number. Then it says which.
fn most_backups(library: Option<Library>, remote: Remote, engine: Engine) -> Router {
    let (to_count, to_change) = (library.clone(), library.clone());
    let now = move || async move {
        let most = from_disk(move || library.map(|l| l.most())).await;
        Json(MostBackups {
            most: most.flatten(),
        })
    };
    let count = move |Path(most): Path<usize>| async move {
        let going = from_disk(move || to_count.map(|l| l.going(most))).await;
        let going = going.unwrap_or_default();
        // The page says up to which day they go.
        let last = going.iter().filter_map(|name| backup::date_in(name)).max();
        let until = last.map(|date| date.format("%Y-%m-%dT%H:%M:%S").to_string());
        Json(serde_json::json!({ "going": going.len(), "until": until }))
    };
    let change = move |headers: HeaderMap, Json(wanted): Json<MostBackups>| async move {
        if !is_own_page(&headers) {
            return StatusCode::FORBIDDEN.into_response();
        }
        if engine.told()["read_only"] == true {
            let problem = serde_json::json!({ "problem": "This server only lets you look." });
            return (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response();
        }
        let done = from_disk(move || to_change.map(|l| l.keep_at_most(wanted.most))).await;
        match done {
            Some(Ok(())) => {
                remote.copy_now(); // S3 has old ones, too
                StatusCode::NO_CONTENT.into_response()
            }
            Some(Err(problem)) => {
                let problem = Json(serde_json::json!({ "problem": problem }));
                (StatusCode::UNPROCESSABLE_ENTITY, problem).into_response()
            }
            None => StatusCode::NOT_FOUND.into_response(),
        }
    };
    Router::new()
        .route("/most-backups", get(now).post(change))
        .route("/most-backups/{most}", get(count))
}

/// How many earlier versions of each preset are kept.
#[derive(Serialize)]
struct MostVersions {
    /// `None` keeps all.
    most: Option<usize>,
    /// If not, more than `most` are there, and none goes until somebody chose.
    chosen: bool,
}

/// What somebody chose for that.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WantedVersions {
    #[serde(deserialize_with = "Option::deserialize")]
    most: Option<usize>,
}

/// The page asks how many earlier versions of each preset are kept, and how many would go with another number. Then it
/// says which.
fn most_versions(library: Option<Library>, engine: Engine) -> Router {
    let (to_count, to_change) = (library.clone(), library.clone());
    let now = move || async move {
        let limit = from_disk(move || library.map(|l| l.versions_limit())).await;
        let Some(limit) = limit else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let (most, chosen) = match limit {
            Limit::All => (None, true),
            Limit::Most(most) => (Some(most), true),
            Limit::Asked(most) => (Some(most), false),
        };
        Json(MostVersions { most, chosen }).into_response()
    };
    let count = move |Path(most): Path<usize>| async move {
        let going = from_disk(move || to_count.map(|l| l.versions_going(most))).await;
        let Some(going) = going else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let presets: BTreeSet<_> = going.iter().map(|one| one.index).collect();
        let last = going.iter().map(|one| one.kept).max();
        let until = last.map(|time| time.format("%Y-%m-%dT%H:%M:%S").to_string());
        let (going, presets) = (going.len(), presets.len());
        Json(serde_json::json!({ "going": going, "presets": presets, "until": until }))
            .into_response()
    };
    let change = move |headers: HeaderMap, Json(wanted): Json<WantedVersions>| async move {
        if !is_own_page(&headers) {
            return StatusCode::FORBIDDEN.into_response();
        }
        let refused = |problem: &str| {
            let problem = Json(serde_json::json!({ "problem": problem }));
            (StatusCode::UNPROCESSABLE_ENTITY, problem).into_response()
        };
        if engine.told()["read_only"] == true {
            return refused("This server only lets you look.");
        }
        match from_disk(move || to_change.map(|l| l.limit_versions(wanted.most))).await {
            Some(Ok(())) => StatusCode::NO_CONTENT.into_response(),
            Some(Err(problem)) => refused(&problem),
            None => StatusCode::NOT_FOUND.into_response(),
        }
    };
    Router::new()
        .route("/most-versions", get(now).post(change))
        .route("/most-versions/{most}", get(count))
}

/// Which apps fit this server. `docs/api.md` says what belongs to it, and when these go up.
#[derive(Serialize)]
struct Api {
    /// Goes up with everything that is new.
    version: u32,
    /// The oldest version that still works as it did. An app made for an older one does not fit.
    oldest: u32,
}
const API: Api = Api {
    version: 4,
    oldest: 1,
};

/// What everybody may ask, whichever page there is: which build and which API this is, and to be let in.
fn way_in(passcode: Option<Passcode>) -> Router {
    Router::new()
        .route("/api", get(async || Json(API)))
        .route("/build", get(|| async { env!("FIREWALKER_BUILD") }))
        .route("/passcode", post(sign_in).with_state(passcode))
}

/// The page that asks for Line 6's files, in place of the app for as long as there are none. `files` takes them in.
/// It is as careful about who asks as the app is.
pub fn setup(files: Router, passcode: Option<Passcode>) -> Router {
    let private = files.layer(middleware::from_fn_with_state(
        passcode.clone(),
        known_phones,
    ));
    // Every answer ends its connection. Otherwise a browser would go on asking this page when the app is there.
    let last = middleware::map_response(async |mut response: Response| {
        let close = HeaderValue::from_static("close");
        response.headers_mut().insert(header::CONNECTION, close);
        response
    });
    Router::new()
        .route("/", asset!("text/html; charset=utf-8", "setup.html"))
        .route(
            "/setup.js",
            asset!("text/javascript; charset=utf-8", "setup.js"),
        )
        .route("/app.css", asset!("text/css; charset=utf-8", "app.css"))
        .route("/icon-180.png", asset!("image/png", "icon-180.png"))
        .merge(private)
        .merge(way_in(passcode))
        .layer(middleware::from_fn(guard))
        .layer(last)
}

/// A public name that this server has, such as `pedal.example.com`, in small letters.
#[derive(Clone, Debug, PartialEq)]
pub struct Name(String);

impl std::str::FromStr for Name {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let is_part = |part: &str| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        if text.split('.').all(is_part) {
            Ok(Self(text.to_ascii_lowercase()))
        } else {
            Err(format!("{text} is not a name such as pedal.example.com"))
        }
    }
}

/// Let phones open the app by this name too. Without it, all public names are turned away.
pub fn also_known_as(app: Router, name: Name) -> Router {
    app.layer(Extension(name))
}

/// Let phones tune with this. Without it, the tuner says that it hears nothing.
pub fn with_tuner(app: Router, tuner: Tuner) -> Router {
    app.layer(Extension(tuner))
}

/// Let phones play these. Without them, there is nothing to play.
pub fn with_tracks(app: Router, tracks: Tracks) -> Router {
    app.layer(Extension(tracks))
}

/// The same, for recording what somebody plays.
pub fn with_ideas(app: Router, ideas: Ideas) -> Router {
    app.layer(Extension(ideas))
}

/// The same, for saying which of the server's own files were damaged.
pub fn with_home(app: Router, home: Home) -> Router {
    app.layer(Extension(home))
}

/// The same, for a computer whose Wi-Fi can be changed.
pub fn with_wifi(app: Router, wifi: Wifi) -> Router {
    app.layer(Extension(wifi))
}

/// Take what phones changed offline, maybe also with other `blocks`. Without this, it is refused.
pub fn with_offline_edits(app: Router, blocks: bool) -> Router {
    app.layer(Extension(offline_edits::Allowed { blocks }))
}

/// The same, for looking for newer versions of the app and checking this one.
pub fn with_releases(app: Router, releases: Releases) -> Router {
    app.layer(Extension(releases))
}

/// The same, for showing how much of the computer is in use.
pub fn with_usage(app: Router, usage: Usage) -> Router {
    app.layer(Extension(usage))
}

/// The newest firmware, or why it is not known.
async fn newest_firmware(newest: Newest) -> Response {
    match newest.look().await {
        Ok(release) => Json(release).into_response(),
        Err(problem) => Json(serde_json::json!({ "problem": problem })).into_response(),
    }
}

/// The stored version of the preset that is playing, if there is one.
async fn saved(State(shared): State<Shared>) -> Response {
    match shared.engine.saved().await {
        Ok(saved) => Json(saved).into_response(),
        Err(problem) => (StatusCode::NOT_FOUND, problem).into_response(),
    }
}

/// Which slots have an amp or effect in them.
#[derive(Serialize)]
struct Found {
    slots: Vec<usize>,
    /// How many slots have not been looked into yet.
    unknown: usize,
}

/// The slots that have the amp or effect with this id, whichever of its versions.
async fn presets_with(models: Option<Arc<Models>>, shared: Shared, id: String) -> Response {
    let list = models.as_deref().map_or(&[][..], Models::list);
    let Some(wanted) = list.iter().find(|m| m.id == id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let inside = match shared.engine.inside().await {
        Ok(inside) => inside,
        Err(problem) => return (StatusCode::NOT_FOUND, problem).into_response(),
    };
    let is_it = |gear: &Gear| {
        gear.name == wanted.name && gear.based_on == wanted.based_on && gear.kind == wanted.kind
    };
    let has_it = |slot: &Option<Vec<Gear>>| slot.iter().flatten().any(is_it);
    let slots = inside.iter().enumerate().filter(|(_, slot)| has_it(slot));
    Json(Found {
        slots: slots.map(|(index, _)| index).collect(),
        unknown: inside.iter().filter(|slot| slot.is_none()).count(),
    })
    .into_response()
}

/// The versions that a slot had before the one it has now.
async fn versions(State(shared): State<Shared>, Path(index): Path<usize>) -> Response {
    match shared.engine.earlier(index).await {
        Ok(versions) => Json(versions).into_response(),
        Err(problem) => (StatusCode::NOT_FOUND, problem).into_response(),
    }
}

/// One of them beside what the slot has now.
async fn compared(
    State(shared): State<Shared>,
    Path((index, backup)): Path<(usize, String)>,
) -> Response {
    both(shared.engine.compared(index, backup).await)
}

/// One of the tries beside what is playing.
async fn compared_try(State(shared): State<Shared>, Path(number): Path<u32>) -> Response {
    both(shared.engine.compared_try(number).await)
}

fn both(compared: Result<Compared, String>) -> Response {
    match compared {
        Ok(compared) => Json(compared).into_response(),
        Err(problem) => (StatusCode::NOT_FOUND, problem).into_response(),
    }
}

/// What a live connection works with.
#[derive(Clone)]
struct Shared {
    engine: Engine,
    favorites: Favorites,
    files: Files,
}

/// Answer whoever connects, until this is dropped. What was asked by then still gets its answer, and connections that
/// wait for a question end, so that the next one goes to whoever listens after this.
///
/// `axum::serve` waits forever for a request to be finished, or for an answer to
/// be taken, so anyone could hold on to connections until there are none left for
/// the phones. This keeps to `limits`.
pub async fn serve(listener: impl Borrow<TcpListener>, app: Router, limits: Limits) {
    let listener = listener.borrow();
    let seats = Seats::new(limits);
    let (_serving, dropped) = watch::channel(());
    loop {
        let Ok((socket, address)) = listener.accept().await else {
            // Such as having too many open. Some may be gone in a moment.
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        // Too many already, so this one is hung up on.
        let Some(seat) = seats.take(address.ip()) else {
            continue;
        };
        // Small messages, that are of no use late.
        let _ = socket.set_nodelay(true);
        let app = app.clone();
        let mut dropped = dropped.clone();
        tokio::spawn(async move {
            let mut server = Builder::new(TokioExecutor::new()).http1_only();
            server
                .http1()
                .timer(TokioTimer::new())
                .header_read_timeout(limits.request)
                .max_buf_size(MOST_BUFFERED);
            let app = TowerToHyperService::new(app.layer(Extension(ConnectInfo(address))));
            let socket = Watched::new(socket, limits.quiet, seat);
            let mut talk = pin!(server.serve_connection_with_upgrades(TokioIo::new(socket), app));
            // An error here is the phone's doing, and it knows.
            tokio::select! {
                _ = talk.as_mut() => return,
                _ = dropped.changed() => talk.as_mut().graceful_shutdown(),
            }
            let _ = talk.await;
        });
    }
}

/// Read files without holding up every other phone meanwhile.
async fn from_disk<T: Send + 'static>(
    read: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    tokio::task::spawn_blocking(read).await.ok().flatten()
}

/// Do what may have to wait for the disk without holding up every other phone meanwhile.
pub(crate) async fn in_the_back<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err("The server could not do that. Try again.".into()))
}

/// The cookie with a phone's key.
const COOKIE: &str = "firewalker";

/// Who asks. With HTTPS, nginx on this computer passes on what phones ask, and says for whom. Anybody
/// else could make that up, so it is not believed from elsewhere.
fn caller(about: &Extensions, headers: &HeaderMap) -> Option<IpAddr> {
    let ConnectInfo(address) = about.get::<ConnectInfo<SocketAddr>>()?;
    let address = address.ip().to_canonical();
    match headers.get("x-real-ip") {
        Some(phone) if address.is_loopback() => {
            let phone: IpAddr = phone.to_str().ok()?.parse().ok()?;
            Some(phone.to_canonical())
        }
        _ => Some(address),
    }
}

/// This computer is let in as it is. Anything else needs the cookie.
async fn known_phones(
    State(passcode): State<Option<Passcode>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(passcode) = passcode else {
        return next.run(request).await;
    };
    let from = caller(request.extensions(), request.headers());
    let from_here = from.is_some_and(|address| address.is_loopback());
    let has_key = request
        .headers()
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .any(|(name, key)| name == COOKIE && passcode.opens(key));
    if from_here || has_key {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

/// Trade the right passcode for a cookie.
async fn sign_in(State(passcode): State<Option<Passcode>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if !is_own_page(&parts.headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(passcode) = passcode else {
        return StatusCode::NO_CONTENT.into_response();
    };
    let guess = tokio::time::timeout(PATIENCE, to_bytes(body, LONGEST_GUESS)).await;
    let Ok(Ok(guess)) = guess else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let from = caller(&parts.extensions, &parts.headers);
    match passcode.guess(&String::from_utf8_lossy(&guess), from).await {
        Guess::Right(key) => {
            let cookie =
                format!("{COOKIE}={key}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Strict");
            (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
        }
        Guess::Wrong => StatusCode::UNAUTHORIZED.into_response(),
        Guess::Busy => StatusCode::TOO_MANY_REQUESTS.into_response(),
    }
}

/// How many seconds this computer has been on. `null` where it does not say, as on Windows.
async fn uptime() -> Json<Option<u64>> {
    let told = tokio::fs::read_to_string("/proc/uptime").await;
    Json(told.ok().and_then(|told| seconds_on(&told)))
}

/// The first of the two numbers in Linux's `/proc/uptime`, without its fraction.
fn seconds_on(told: &str) -> Option<u64> {
    told.split(['.', ' ']).next()?.parse().ok()
}

/// A photo or drawing of a model. These hardly ever change under the same name, so
/// a phone keeps them for a day, and after that only asks whether they are still right.
async fn picture(models: Option<Arc<Models>>, name: String, asked: HeaderMap) -> Response {
    let Some(path) = models.and_then(|m| m.picture_path(&name)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let kind = match path.extension().and_then(|kind| kind.to_str()) {
        Some("jpg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        _ => "image/png",
    };
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let day = [(header::CACHE_CONTROL, "max-age=86400")];
            (day, Ready::new(kind, bytes).answer(&asked)).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// What makes the pedal or the backups be read. A page elsewhere could not see the answer, but could
/// ask again and again. Browsers let no other site send a header like this one, and say where a
/// request comes from only with HTTPS.
const KEEP_BUSY: [&str; 7] = [
    "/setlist",
    "/presets/",
    "/saved",
    "/versions/",
    "/tries/",
    "/own-presets",
    "/offline-edits",
];
pub(crate) const OWN_MARK: &str = "x-firewalker";

/// Turn away requests addressed to a public name. A hostile web page can point
/// its own domain at this machine, and that is what such a request looks like.
async fn guard(request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    let own = request.extensions().get::<Name>();
    let is_own = own.is_some_and(|Name(own)| *own == name_in(host));
    if !is_local_host(host) && !is_own {
        return (
            StatusCode::FORBIDDEN,
            "Open this app by the Pi's address, its .local name or the one given with --name.",
        )
            .into_response();
    }
    let csp = HeaderValue::from_str(&csp(host));
    let path = request.uri().path();
    let keeps_busy = KEEP_BUSY.iter().any(|start| path.starts_with(start));
    if keeps_busy && !request.headers().contains_key(OWN_MARK) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let known = request.headers().get(header::IF_NONE_MATCH).cloned();
    let is_get = request.method() == Method::GET;
    let mut response = next.run(request).await;
    if is_get
        && response.status() == StatusCode::OK
        && !response.headers().contains_key(header::CACHE_CONTROL)
        && !response.headers().contains_key(header::ETAG)
    {
        response = only_if_new(response, known).await;
    }
    let headers = response.headers_mut();
    if let Ok(csp) = csp {
        headers.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Other sites cannot show its pictures either, to tell whether it is here.
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-cache"));
    response
}

/// A phone that kept an answer from before says so, by its tag. If it would get
/// the same one again, it is told that instead. All answers here are in memory.
async fn only_if_new(response: Response, known: Option<HeaderValue>) -> Response {
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = to_bytes(body, usize::MAX).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let tag = ready::tag(&bytes);
    let same = known.as_ref() == Some(&tag);
    parts.headers.insert(header::ETAG, tag);
    if same {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// An address, a name with no dots in it, or one that ends in `.local`.
fn is_local_host(host: &str) -> bool {
    let name = name_in(host);
    !name.is_empty()
        && (name.parse::<IpAddr>().is_ok() || !name.contains('.') || name.ends_with(".local"))
}

/// The name or address that a request is for, without the port, in small letters.
fn name_in(host: &str) -> String {
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else {
        host.split(':').next().unwrap_or_default()
    };
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// Browsers let any page open a socket to any address, so the page has to be ours.
/// Programs that are not browsers send no origin.
pub(crate) fn is_own_page(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let origin = origin
        .to_str()
        .ok()
        .and_then(|o| o.split_once("://"))
        .map(|(_, authority)| authority);
    origin.is_some() && origin == host
}

/// Take nothing large. The size of a message only counts once all of it is here, and that of a frame
/// as soon as it is announced: many that never end would fill the memory.
fn small_messages(ws: WebSocketUpgrade) -> WebSocketUpgrade {
    ws.max_message_size(MAX_MESSAGE).max_frame_size(MAX_MESSAGE)
}

/// Open the live connection, if it is our own page that asks.
async fn live(
    State(shared): State<Shared>,
    tracks: Option<Extension<Tracks>>,
    ideas: Option<Extension<Ideas>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    small_messages(ws).on_upgrade(move |socket| {
        let players = Players {
            tracks: tracks.map(|Extension(tracks)| tracks),
            ideas: ideas.map(|Extension(ideas)| ideas),
        };
        serve_phone(socket, shared, players)
    })
}

/// What plays and records, as far as it is there.
struct Players {
    tracks: Option<Tracks>,
    ideas: Option<Ideas>,
}

/// Tell a phone all the news and pass on its commands, until it is gone.
async fn serve_phone(mut socket: WebSocket, shared: Shared, players: Players) {
    let Players { tracks, ideas } = &players;
    let (mut engine, mut favorites) = (shared.engine.clone(), shared.favorites.clone());
    let mut notes = favorites.notes.news.clone();
    let mut blocks = favorites.blocks.news.clone();
    let mut setlists = favorites.setlists.news.clone();
    let mut songs = tracks.as_ref().map(|tracks| tracks.list.clone());
    let mut player = tracks.as_ref().map(|tracks| tracks.player.clone());
    let mut recorded = ideas.as_ref().map(|ideas| ideas.list.clone());
    let mut recorder = ideas.as_ref().map(|ideas| ideas.recorder.clone());
    let (later, mut answers) = mpsc::channel::<String>(16);
    let mut tick = tokio::time::interval(TICK);
    favorites.news.mark_changed();
    notes.mark_changed();
    blocks.mark_changed();
    setlists.mark_changed();
    engine.presets.mark_changed();
    engine.state.mark_changed();
    let all = [&mut songs, &mut player, &mut recorded, &mut recorder];
    for news in all.into_iter().flatten() {
        news.mark_changed();
    }
    loop {
        let outgoing: String = tokio::select! {
            // Presets first, so a phone always has names for the state it gets.
            biased;
            changed = favorites.news.changed() => match changed {
                Ok(()) => latest(&mut favorites.news),
                Err(_) => return,
            },
            changed = notes.changed() => match changed {
                Ok(()) => latest(&mut notes),
                Err(_) => return,
            },
            changed = blocks.changed() => match changed {
                Ok(()) => latest(&mut blocks),
                Err(_) => return,
            },
            changed = setlists.changed() => match changed {
                Ok(()) => latest(&mut setlists),
                Err(_) => return,
            },
            changed = engine.presets.changed() => match changed {
                Ok(()) => latest(&mut engine.presets),
                Err(_) => return,
            },
            changed = engine.state.changed() => match changed {
                Ok(()) => latest(&mut engine.state),
                Err(_) => return,
            },
            Some(message) = next(&mut songs) => message,
            Some(message) = next(&mut player) => message,
            Some(message) = next(&mut recorded) => message,
            Some(message) = next(&mut recorder) => message,
            Some(answer) = answers.recv() => answer,
            _ = tick.tick() => r#"{"type":"tick"}"#.into(),
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => match hear(&shared, &players, &text, &later).await {
                    Some(answer) => answer,
                    None => continue,
                },
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => continue,
            },
        };
        if socket.send(Message::Text(outgoing.into())).await.is_err() {
            return;
        }
    }
}

/// Tell a phone what the tuner hears, for as long as it has it open.
async fn tuner(
    tuner: Option<Extension<Tuner>>,
    ideas: Option<Extension<Ideas>>,
    Query(manners): Query<Manners>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(Extension(tuner)) = tuner else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if manners.unless_recording && ideas.is_some_and(|Extension(ideas)| ideas.is_recording()) {
        return StatusCode::CONFLICT.into_response();
    }
    small_messages(ws).on_upgrade(async move |socket| {
        tell_what_is_heard(socket, &tuner).await;
        // Whoever leaves the tuner is heard again, also if it is still open on another phone.
        tuner.mute(false);
    })
}

async fn tell_what_is_heard(mut socket: WebSocket, tuner: &Tuner) {
    let mut news = tuner.listen();
    let mut tick = tokio::time::interval(TICK);
    let mut last_seen = Instant::now();
    news.mark_changed();
    loop {
        let outgoing = tokio::select! {
            changed = news.changed() => {
                if changed.is_err() {
                    return;
                }
                let heard = serde_json::json!(*news.borrow_and_update()).to_string();
                Message::Text(heard.into())
            }
            // A phone that has gone without a word must not keep the pedal muted. Browsers answer by themselves.
            _ = tick.tick() => {
                if last_seen.elapsed() > GONE {
                    return;
                }
                Message::Ping(Bytes::new())
            }
            incoming = socket.recv() => {
                last_seen = Instant::now();
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(wish) = serde_json::from_str::<Wish>(&text) {
                            tuner.mute(wish.mute);
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                    Some(Ok(_)) => {}
                }
                continue;
            }
        };
        if socket.send(outgoing).await.is_err() {
            return;
        }
    }
}

/// How a phone opens the tuner.
#[derive(Deserialize)]
struct Manners {
    /// Not if that would end a recording. Without this it does, as it always did.
    #[serde(default)]
    unless_recording: bool,
}

/// What a phone asks of the tuner.
#[derive(Deserialize)]
struct Wish {
    mute: bool,
}

/// Wait for news from something that is not always there.
async fn next(news: &mut Option<watch::Receiver<Arc<str>>>) -> Option<String> {
    let news = news.as_mut()?;
    news.changed().await.ok()?;
    Some(latest(news))
}

/// The newest message, marked as seen.
fn latest(channel: &mut watch::Receiver<Arc<str>>) -> String {
    channel.borrow_and_update().to_string()
}

/// How a phone hears what became of its command: always if something went wrong, and otherwise only if it gave the
/// command a number.
fn answer_json(request: Option<u64>, outcome: &Result<(), String>) -> Option<String> {
    let mut answer = match (outcome, request) {
        (Ok(()), None) => return None,
        // A backup or a move only begins here. The state says how it goes on.
        (Ok(()), Some(_)) => serde_json::json!({ "type": "accepted" }),
        (Err(message), _) => serde_json::json!({ "type": "error", "message": message }),
    };
    if let Some(request) = request {
        answer["request"] = request.into();
    }
    Some(answer.to_string())
}

/// What is said about a command that nobody knows.
const NOT_UNDERSTOOD: &str = "That request was not understood.";

/// The number that a phone gave its command, and the command without it. Most have none.
fn numbered(text: &str) -> (Option<u64>, Result<Cow<'_, str>, String>) {
    #[derive(Deserialize)]
    struct Numbered {
        #[serde(default)]
        request: Option<Value>,
    }
    // Only an object can have one. What else there is gets refused later, as ever.
    let found = if text.trim_start().starts_with('{') {
        serde_json::from_str(text).map(|Numbered { request }| request)
    } else {
        Ok(None)
    };
    let request = match found {
        Ok(None) => return (None, Ok(text.into())),
        Ok(Some(request)) => request.as_u64(),
        Err(_) => None,
    };
    let Some(request) = request else {
        return (None, Err(NOT_UNDERSTOOD.into()));
    };
    // The rest may still make no sense. Whoever sent it hears that with its number.
    let command = match serde_json::from_str::<Map<String, Value>>(text) {
        Ok(mut command) => {
            command.remove("request");
            Ok(Value::Object(command).to_string().into())
        }
        Err(_) => Err(NOT_UNDERSTOOD.into()),
    };
    (Some(request), command)
}

/// Do what a phone asks. Gives the answer if there is one right away. Others go to `later`.
async fn hear(
    shared: &Shared,
    players: &Players,
    text: &str,
    later: &mpsc::Sender<String>,
) -> Option<String> {
    let (request, command) = numbered(text);
    let command = match command {
        Ok(command) => command,
        Err(problem) => return answer_json(request, &Err(problem)),
    };
    let pending = match handle(shared, players, &command).await {
        Ok(None) => return answer_json(request, &Ok(())),
        Err(problem) => return answer_json(request, &Err(problem)),
        Ok(Some(pending)) => pending,
    };
    let later = later.clone();
    tokio::spawn(async move {
        let outcome = match (pending.await, request) {
            (Some(outcome), _) => outcome,
            (None, Some(_)) => {
                Err("The server stopped before it could say whether that was done.".into())
            }
            (None, None) => return,
        };
        if let Some(answer) = answer_json(request, &outcome) {
            let _ = later.send(answer).await;
        }
    });
    None
}

/// The requests that are not for the pedal as they are: it knows nothing of
/// favorites, notes, blocks, or files.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Ours {
    SetFavorite {
        index: u8,
        starred: bool,
    },
    SetNote {
        index: u8,
        note: String,
        /// What it is to replace, if the phone says so.
        was: Option<String>,
    },
    KeepBlock {
        block: KeptBlock,
    },
    ForgetBlock {
        name: String,
    },
    Import(Import),
    InstallResponses {
        files: Vec<Install>,
    },
}

/// What becomes of a command for the pedal. `None` if nobody will ever know.
type Pending = Pin<Box<dyn Future<Output = Option<Result<(), String>>> + Send>>;

/// Pass a command for the pedal on without waiting for it, so a fast-moving knob can queue up
/// and be thinned out. What is kept here is done when this returns `None`, which can take the disk a moment.
async fn handle(shared: &Shared, players: &Players, text: &str) -> Result<Option<Pending>, String> {
    let done = |outcome: Result<(), String>| outcome.map(|()| None);
    let Players { tracks, ideas } = players;
    if let (Some(tracks), Ok(order)) = (tracks, serde_json::from_str::<Order>(text)) {
        let tracks = tracks.clone();
        return done(in_the_back(move || tracks.follow(order)).await);
    }
    if let (Some(ideas), Ok(order)) = (ideas, serde_json::from_str::<ideas::Order>(text)) {
        let ideas = ideas.clone();
        return done(in_the_back(move || ideas.follow(order)).await);
    }
    if let Ok(wish) = serde_json::from_str(text) {
        let setlists = shared.favorites.setlists.clone();
        return done(in_the_back(move || setlists.follow_wish(wish)).await);
    }
    let mut deleted = None;
    let answer = match serde_json::from_str(text) {
        Ok(Ours::SetFavorite { index, starred }) => {
            let favorites = shared.favorites.clone();
            return done(in_the_back(move || favorites.set(index, starred)).await);
        }
        Ok(Ours::SetNote { index, note, was }) => {
            let notes = shared.favorites.notes.clone();
            return done(in_the_back(move || notes.replace(index, &note, was.as_deref())).await);
        }
        Ok(Ours::KeepBlock { block }) => {
            let blocks = shared.favorites.blocks.clone();
            return done(in_the_back(move || blocks.keep(block)).await);
        }
        Ok(Ours::ForgetBlock { name }) => {
            let blocks = shared.favorites.blocks.clone();
            return done(in_the_back(move || blocks.forget(&name)).await);
        }
        Ok(Ours::Import(wanted)) => shared.files.import(&shared.engine, &wanted)?,
        Ok(Ours::InstallResponses { files }) => shared.files.install(&shared.engine, files)?,
        Err(_) => {
            let command: Command = serde_json::from_str(text).map_err(|_| NOT_UNDERSTOOD)?;
            if let Command::DeletePreset { index, .. } = &command {
                deleted = u8::try_from(*index).ok();
            }
            shared.engine.send(command)?
        }
    };
    let notes = shared.favorites.notes.clone();
    let tracks = tracks.clone();
    Ok(Some(Box::pin(async move {
        match (answer.await, deleted) {
            // The note was about what is gone, and the tracks were for it.
            (Ok(Ok(())), Some(index)) => in_the_back(move || {
                let forgotten = tracks.map_or(Ok(()), |tracks| tracks.forget_preset(index));
                notes.set(index, "").and(forgotten)
            })
            .await
            .into(),
            (Ok(outcome), _) => Some(outcome),
            (Err(_), _) => None,
        }
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_the_same_without_its_number() {
        for plain in [r#"{"type":"undo","epoch":3}"#, r#"["undo",3]"#, "nonsense"] {
            assert_eq!(numbered(plain), (None, Ok(plain.into())));
        }
        let (request, command) = numbered(r#"{"request":7,"type":"undo","epoch":3}"#);
        assert_eq!(request, Some(7));
        let command: Value = serde_json::from_str(&command.unwrap()).unwrap();
        assert_eq!(command, serde_json::json!({ "type": "undo", "epoch": 3 }));
        let refused = || Err(NOT_UNDERSTOOD.into());
        for bad in [r#"{"request":"7"}"#, r#"{"request":-1}"#, r#"{"request""#] {
            assert_eq!(numbered(bad), (None, refused()), "{bad}");
        }
        let too_large = r#"{"request":7,"type":"set_tempo","epoch":3,"bpm":1e999}"#;
        assert_eq!(numbered(too_large), (Some(7), refused()));
    }

    #[test]
    fn linux_says_how_long_it_has_been_on() {
        assert_eq!(seconds_on("86713.45 341020.11\n"), Some(86713));
        assert_eq!(seconds_on("7 3\n"), Some(7));
        assert_eq!(seconds_on(""), None);
        assert_eq!(seconds_on("up a while"), None);
    }

    #[test]
    fn only_local_names_are_served() {
        for ok in [
            "localhost:8080",
            "192.168.1.20:8080",
            "raspberrypi",
            "raspberrypi.local:8080",
            "[fe80::1]:8080",
        ] {
            assert!(is_local_host(ok), "{ok}");
        }
        for bad in ["", "evil.example", "evil.example:8080", "x.local.evil.com"] {
            assert!(!is_local_host(bad), "{bad}");
        }
    }

    #[test]
    fn only_a_name_can_be_the_servers_own() {
        assert_eq!(
            "Pedal.Example.com".parse(),
            Ok(Name("pedal.example.com".into()))
        );
        for bad in [
            "",
            ".",
            "a..b",
            "http://a.b",
            "a.b:80",
            "a.b/",
            "*.b",
            "a b",
        ] {
            assert!(bad.parse::<Name>().is_err(), "{bad}");
        }
    }
}
