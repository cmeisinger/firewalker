//! Copying to S3 and back, with a pretend one on this computer.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use firewalker::backup::limit::Limit;
use firewalker::backup::{Kind, Library};
use firewalker::calm::Calm;
use firewalker::card::Turn;
use firewalker::favorites::Favorites;
use firewalker::ideas::Ideas;
use firewalker::remote::{Choice, Remote, Sounds, Status, Typed, try_restore};
use firewalker::s3::{Access, Keys};
use firewalker::tracks::{Order, Tracks};

/// What the pretend S3 has, and what it says to anything new.
#[derive(Clone, Default)]
struct Storage {
    files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    refusal: Arc<Mutex<Option<&'static str>>>,
    /// A part of the names that it does not take.
    refused: Arc<Mutex<Option<&'static str>>>,
    /// A part of the names that it has in its archive, and does not give away.
    kept_back: Arc<Mutex<Option<&'static str>>>,
    asked: Arc<Mutex<usize>>,
    written: Arc<Mutex<usize>>,
    /// Whether the key may remove files.
    may_delete: Arc<Mutex<bool>>,
    /// A file here that goes with the first one there, as if somebody chose something just then.
    goes_too: Arc<Mutex<Option<PathBuf>>>,
    /// A part of the names that take forever to arrive.
    stuck: Arc<Mutex<Option<&'static str>>>,
    /// Whether one of those is on its way.
    is_stuck: Arc<Mutex<bool>>,
    /// Whether it deletes nothing for now, and lets everybody wait for that.
    slow: Arc<Mutex<bool>>,
}

async fn take(
    State(storage): State<Storage>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Vec<u8>) {
    *storage.asked.lock().unwrap() += 1;
    let signed = headers["authorization"].to_str().unwrap();
    let start = "AWS4-HMAC-SHA256 Credential=AKID/";
    assert!(signed.starts_with(start), "{signed}");
    assert!(signed.contains("/eu-west-1/s3/aws4_request"), "{signed}");
    assert!(!signed.contains("secret"), "the secret is never sent");
    if let Some(code) = *storage.refusal.lock().unwrap() {
        let answer = format!("<Error><Code>{code}</Code></Error>");
        return (StatusCode::FORBIDDEN, answer.into());
    }
    let stuck = *storage.stuck.lock().unwrap();
    if uri.query().is_none() && stuck.is_some_and(|part| uri.path().contains(part)) {
        *storage.is_stuck.lock().unwrap() = true;
        std::future::pending::<()>().await;
    }
    while method == Method::DELETE && *storage.slow.lock().unwrap() {
        *storage.is_stuck.lock().unwrap() = true;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut files = storage.files.lock().unwrap();
    if method == Method::PUT {
        let refused = *storage.refused.lock().unwrap();
        if refused.is_some_and(|part| uri.path().contains(part)) {
            return (StatusCode::INTERNAL_SERVER_ERROR, vec![]);
        }
        *storage.written.lock().unwrap() += 1;
        files.insert(uri.path().into(), body.to_vec());
        return (StatusCode::OK, vec![]);
    }
    if method == Method::DELETE {
        if !*storage.may_delete.lock().unwrap() {
            let answer = "<Error><Code>AccessDenied</Code></Error>";
            return (StatusCode::FORBIDDEN, answer.into());
        }
        files.remove(uri.path());
        if let Some(path) = storage.goes_too.lock().unwrap().take() {
            fs::remove_file(path).unwrap();
        }
        return (StatusCode::NO_CONTENT, vec![]);
    }
    assert_eq!(method, Method::GET);
    let kept_back = *storage.kept_back.lock().unwrap();
    if uri.query().is_none() && kept_back.is_some_and(|part| uri.path().contains(part)) {
        let answer = "<Error><Code>InvalidObjectState</Code></Error>";
        return (StatusCode::FORBIDDEN, answer.into());
    }
    match uri.query() {
        Some(query) => (StatusCode::OK, list(&files, uri.path(), query).into()),
        None => match files.get(uri.path()) {
            Some(file) => (StatusCode::OK, file.clone()),
            None => (StatusCode::NOT_FOUND, vec![]),
        },
    }
}

/// What was meant by a name or a part of a question in an address.
fn plain(text: &str) -> String {
    let mut parts = text.split('%');
    let mut bytes = parts.next().unwrap().as_bytes().to_vec();
    for part in parts {
        bytes.push(u8::from_str_radix(&part[..2], 16).unwrap());
        bytes.extend(&part.as_bytes()[2..]);
    }
    String::from_utf8(bytes).unwrap()
}

/// Two names at a time and in order, as S3 does it with a thousand.
fn list(files: &BTreeMap<String, Vec<u8>>, bucket: &str, query: &str) -> String {
    assert!(
        !query.contains("%2B"),
        "curl on a Raspberry Pi signs a plus wrongly: {query}"
    );
    let asked: BTreeMap<_, _> = query.split('&').filter_map(|p| p.split_once('=')).collect();
    assert_eq!(asked["list-type"], "2");
    let start = plain(asked["prefix"]);
    let after = asked
        .get("start-after")
        .map_or(String::new(), |name| plain(name));
    let mut names: Vec<_> = files
        .keys()
        .filter_map(|name| Some((name.strip_prefix(bucket)?, files[name].len())))
        .map(|(name, size)| (plain(name.trim_start_matches('/')), size))
        .filter(|(name, _)| name.starts_with(&start) && *name > after)
        .collect();
    names.sort();
    let mut answer = String::from("<ListBucketResult>");
    for (name, size) in names.iter().take(2) {
        // Too much for a backup, and it does not say so.
        let size = if *size > 32 * 1024 * 1024 { 5 } else { *size };
        let key = name.replace('&', "&amp;");
        write!(
            answer,
            "<Contents><Key>{key}</Key><LastModified>then</LastModified><Size>{size}</Size></Contents>"
        )
        .unwrap();
    }
    if names.len() > 2 {
        answer += "<NextContinuationToken>a+/=</NextContinuationToken>";
    }
    answer + "</ListBucketResult>"
}

impl Storage {
    async fn open(&self) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new().fallback(take).with_state(self.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        address
    }

    /// Put a file there, by its name as it is in an address.
    fn put(&self, name: &str, bytes: &[u8]) {
        let name = format!("/bucket/my%20pedal/{name}");
        self.files.lock().unwrap().insert(name, bytes.into());
    }

    fn names(&self) -> Vec<String> {
        self.files.lock().unwrap().keys().cloned().collect()
    }
}

/// A folder like the server's own, gone again afterwards.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("firewalker-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("backups/before saving")).unwrap();
        Self(folder)
    }

    /// Put a file there, as if some seconds ago.
    fn put(&self, name: &str, text: &str, seconds: u64) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        let when = SystemTime::now() - Duration::from_secs(seconds);
        file.set_modified(when).unwrap();
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn start(home: &Path, address: SocketAddr) -> Remote {
    start_with(home, address, starred_in(home))
}

fn starred_in(home: &Path) -> Favorites {
    Favorites::load(Some(home.join("favorites.json")))
}

fn start_with(home: &Path, address: SocketAddr, favorites: Favorites) -> Remote {
    let access = move || Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    Remote::start(
        Some(home.into()),
        home,
        favorites,
        Sounds::default(),
        access,
        || (),
        Calm::default(),
    )
}

fn choice(bucket: &str) -> Choice {
    Choice {
        enabled: true,
        bucket: bucket.into(),
        region: "eu-west-1".into(),
        folder: "my pedal".into(),
    }
}

/// How it is once it has nothing left to do.
async fn done(remote: &Remote) -> Status {
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let status = remote.status();
        if !status.copying && !status.restoring {
            return status;
        }
    }
    panic!("still copying: {:?}", remote.status());
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_kept_is_copied_once() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("copied");
    home.put("favorites.json", "[3]", 60);
    home.put("backups/before saving/01A Größe (2).hlx", "one", 60);
    for index in 0..60 {
        home.put(&format!("backups/{index}"), "a preset", 60);
    }
    home.put("passcode.txt", "12345678", 60);
    home.put("backups/being written", "half", 0);
    fs::create_dir(home.0.join("backups/.automatic")).unwrap();
    home.put(
        "backups/.automatic/01A Lead.hxpreset",
        "maybe nothing new",
        60,
    );

    let remote = start(&home.0, address);
    assert!(!done(&remote).await.choice.enabled);
    assert_eq!(storage.names(), [""; 0], "not before somebody asks for it");
    remote.choose(choice("bucket")).unwrap();
    let status = done(&remote).await;
    assert_eq!(
        (status.problem, status.copied, status.waiting),
        (None, 62, 0)
    );
    assert!(status.last.is_some());
    let names = storage.names();
    assert_eq!(names.len(), 62);
    let odd = "/bucket/my%20pedal/backups/before%20saving/01A%20Gr%C3%B6%C3%9Fe%20%282%29.hlx";
    assert_eq!(storage.files.lock().unwrap()[odd], b"one");
    assert!(
        names
            .iter()
            .all(|n| !n.contains("passcode") && !n.contains("being"))
    );

    // Only what is new, also after a restart.
    storage.files.lock().unwrap().clear();
    home.put("favorites.json", "[5]", 30);
    let remote = start(&home.0, address);
    assert_eq!(done(&remote).await.copied, 62);
    for _ in 0..100 {
        if !storage.names().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(storage.names(), ["/bucket/my%20pedal/favorites.json"]);

    // Another bucket has none of it yet, and off is off.
    remote.choose(choice("other")).unwrap();
    assert_eq!(done(&remote).await.copied, 62);
    assert_eq!(storage.names().len(), 63);
    let off = Choice {
        enabled: false,
        ..choice("other")
    };
    remote.choose(off).unwrap();
    home.put("favorites.json", "[7]", 20);
    remote.copy_now();
    done(&remote).await;
    assert_eq!(storage.names().len(), 63);
}

#[tokio::test(flavor = "multi_thread")]
async fn how_the_pi_is_set_up_is_copied_but_no_secret() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("setup");
    home.put("favorites.json", "[3]", 60);
    home.put("etc/firewalker.conf", "OPTIONS=\"--no-passcode\"", 60);
    home.put("etc/nginx/conf.d/firewalker.conf", "server {}", 60);
    let secret = "AWS_SECRET_ACCESS_KEY=typed by somebody";
    home.put("etc/nginx/firewalker-app.conf", secret, 60);
    home.put("etc/letsencrypt/firewalker-aws", "a key", 60);

    // The folder of the server is also where the computer's files begin here.
    let remote = start(&home.0, address);
    assert!(remote.status().has_setup);
    remote.choose(choice("bucket")).unwrap();
    let status = done(&remote).await;
    assert_eq!(status.copied, 3);
    assert_eq!(status.left_out, ["/etc/nginx/firewalker-app.conf"]);
    assert_eq!(status.unread, [""; 0]);
    let rules = "etc/udev/rules.d/70-firewalker.rules";
    home.put(rules, &"x".repeat(64 * 1024 + 1), 60);
    assert_eq!(remote.status().unread, [format!("/{rules}")]);
    fs::remove_file(home.0.join(rules)).unwrap();
    let system = "/bucket/my%20pedal/system/etc";
    assert_eq!(
        storage.names(),
        [
            "/bucket/my%20pedal/favorites.json".to_string(),
            format!("{system}/firewalker.conf"),
            format!("{system}/nginx/conf.d/firewalker.conf"),
        ]
    );
    assert!(!home.0.join("remote-storage.setup").exists());
    // A server from before this asked whether to copy that, and wrote down the answer.
    let file = home.0.join("remote-storage.json");
    let kept = fs::read_to_string(&file).unwrap();
    let before = kept.replacen('{', r#"{"setup":false,"#, 1);
    fs::write(&file, before).unwrap();
    assert!(start(&home.0, address).status().choice.enabled);
    // It is not brought back: nothing from outside may change how the computer works.
    fs::remove_file(home.0.join("etc/firewalker.conf")).unwrap();
    remote.restore().unwrap();
    assert_eq!(done(&remote).await.restore_problem, None);
    assert!(!home.0.join("etc/firewalker.conf").exists() && !home.0.join("system").exists());
}

/// A track as the list of them has it.
fn track(id: &str, name: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"{name}","seconds":9.5,"bytes":5,"volume":40,"loop":[1.0,2.5]}}"#
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn backing_tracks_go_there_and_come_back() {
    let storage = Storage::default();
    let address = storage.open().await;
    let [one, two, three] = ["00000000000000a1", "00000000000000a2", "00000000000000a3"];
    let home = Home::new("tracks");
    let list = [track(one, "Blues in A"), track(two, "Slow one")].join(",");
    home.put(
        "tracks.json",
        &format!(r#"{{"tracks":[{list}],"stereo":false}}"#),
        60,
    );
    home.put(&format!("tracks/{one}"), "song1", 60);
    home.put(&format!("tracks/{two}"), "song2", 60);
    home.put(&format!("tracks/{three}.part"), "half", 60);
    let remote = start(&home.0, address);
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.copied, 3, "not what is on its way");
    let folder = "/bucket/my%20pedal/tracks";
    let names = [
        format!("{folder}.json"),
        format!("{folder}/{one}"),
        format!("{folder}/{two}"),
    ];
    assert_eq!(storage.names(), names);

    // A new server has another one, and gets those two. One that leads elsewhere does not count.
    let list = [
        track(one, "Blues in A"),
        track(two, "Slow one"),
        track("../../../evil", "x"),
    ];
    let list = format!(r#"{{"tracks":[{}],"stereo":false}}"#, list.join(","));
    storage.put("tracks.json", list.as_bytes());
    let new = Home::new("new-tracks");
    new.put(
        "tracks.json",
        &format!(r#"{{"tracks":[{}]}}"#, track(three, "New")),
        60,
    );
    new.put(&format!("tracks/{three}"), "song3", 60);
    let tracks =
        || Tracks::of_the_pedal(new.0.clone(), Turn::default(), true, None, Calm::default());
    let here = tracks();
    let access = move || Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    let favorites = starred_in(&new.0);
    let songs = songs_only(here.clone());
    let remote = Remote::start(
        Some(new.0.clone()),
        &new.0,
        favorites,
        songs,
        access,
        || (),
        Calm::default(),
    );
    let off = Choice {
        enabled: false,
        ..choice("bucket")
    };
    remote.choose(off).unwrap();
    remote.restore().unwrap();
    let status = done(&remote).await;
    assert_eq!((status.restored, status.restore_problem), (Some(2), None));
    assert_eq!(fs::read(new.0.join("tracks").join(two)).unwrap(), b"song2");
    assert!(!new.0.join("evil").exists() && !new.0.join("remote-storage.partial").exists());
    // It can be used at once, and is still there after a restart.
    let name = "Slower".to_string();
    here.follow(Order::RenameTrack {
        id: two.into(),
        name,
    })
    .unwrap();
    let kept = fs::read_to_string(new.0.join("tracks.json")).unwrap();
    for name in ["New", "Blues in A", "Slower"] {
        assert!(kept.contains(name), "{name}: {kept}");
    }
    drop(tracks());

    // One that is not there is said, and a damaged list too. Everything else comes.
    here.follow(Order::DeleteTrack { id: one.into() }).unwrap();
    here.follow(Order::DeleteTrack { id: two.into() }).unwrap();
    storage.files.lock().unwrap().remove(&names[2]);
    remote.restore().unwrap();
    let problem = done(&remote).await.restore_problem.unwrap();
    assert!(
        problem.starts_with("Some of the tracks are not there."),
        "{problem}"
    );
    assert!(new.0.join("tracks").join(one).exists());
    storage.put("tracks.json", b"{");
    remote.restore().unwrap();
    let problem = done(&remote).await.restore_problem.unwrap();
    assert!(problem.contains("list of tracks is damaged"), "{problem}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_explained_and_tried_again() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("refused");
    home.put("favorites.json", "[3]", 60);
    home.put("backups/one", "one", 60);
    *storage.refusal.lock().unwrap() = Some("AccessDenied");
    let remote = start(&home.0, address);
    remote.choose(choice("bucket")).unwrap();
    let status = done(&remote).await;
    assert!(status.problem.unwrap().contains("may not put"));
    assert_eq!((status.copied, status.waiting), (0, 2));
    let asked = *storage.asked.lock().unwrap();
    assert_eq!(
        asked, 2,
        "one to look, one to put, and no use trying the rest"
    );

    *storage.refusal.lock().unwrap() = None;
    remote.copy_now();
    let status = done(&remote).await;
    assert_eq!((status.problem, status.copied), (None, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_missing_is_said() {
    let home = Home::new("missing");
    home.put("favorites.json", "[3]", 60);
    let nobody = Remote::start(
        Some(home.0.clone()),
        &home.0,
        starred_in(&home.0),
        Sounds::default(),
        Access::default,
        || (),
        Calm::default(),
    );
    nobody.choose(choice("bucket")).unwrap();
    let status = done(&nobody).await;
    assert!(!status.has_keys && status.problem.unwrap().contains("no S3 keys"));

    let closed = start(&home.0, "127.0.0.1:1".parse().unwrap());
    let status = done(&closed).await;
    let status = if status.problem.is_some() {
        status
    } else {
        closed.copy_now();
        done(&closed).await
    };
    assert!(status.problem.unwrap().contains("could not be reached"));

    fs::write(home.0.join("remote-storage.json"), "nonsense").unwrap();
    let broken = Remote::start(
        Some(home.0.clone()),
        &home.0,
        starred_in(&home.0),
        Sounds::default(),
        Access::default,
        || (),
        Calm::default(),
    );
    let status = broken.status();
    assert!(!status.choice.enabled && status.choice.bucket.is_empty());
    let aside = fs::read_to_string(home.0.join("remote-storage.damaged"));
    assert_eq!(aside.unwrap(), "nonsense");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_list_does_not_replace_the_one_there() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("damaged");
    let id = "00000000000000a1";
    let tracks = |name: &str| format!(r#"{{"tracks":[{}]}}"#, track(id, name));
    home.put("favorites.json", "[3,9]", 60);
    home.put("notes.json", r#"{"3":"Neck pickup"}"#, 60);
    let block = r#"[{"name":"Lead","gear":"Brit Plexi","category":"amp","knobs":[]}]"#;
    home.put("blocks.json", block, 60);
    let sets = r#"[{"id":7,"name":"Friday","songs":[{"id":8,"name":"Encore","preset":3}]}]"#;
    home.put("setlists.json", sets, 60);
    home.put("tracks.json", &tracks("Blues in A"), 60);
    home.put(&format!("tracks/{id}"), "song1", 60);
    let remote = start(&home.0, address);
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.copied, 6);

    // The power went. Before anybody noticed that, there is a new star.
    home.put("favorites.json", "", 40);
    home.put("notes.json", "{", 40);
    home.put("blocks.json", "[", 40);
    home.put("setlists.json", "[{", 40);
    let list = tracks("Blues in A").replace(id, "../x");
    home.put("tracks.json", &list, 40);
    let access = move || Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    let favorites = starred_in(&home.0);
    let turn = Turn::default();
    let songs = Tracks::of_the_pedal(home.0.clone(), turn, true, None, Calm::default());
    let phone = favorites.clone();
    let remote = Remote::start(
        Some(home.0.clone()),
        &home.0,
        favorites,
        songs_only(songs),
        access,
        || (),
        Calm::default(),
    );
    phone.set(1, true).unwrap();
    // What has just changed is not copied yet.
    for name in ["favorites.json", "tracks.json"] {
        let text = fs::read_to_string(home.0.join(name)).unwrap();
        home.put(name, &text, 30);
    }
    remote.copy_now();
    assert_eq!(done(&remote).await.problem, None);
    let kept = |name: &str| {
        let files = storage.files.lock().unwrap();
        let earlier = files
            .iter()
            .filter(|(place, _)| place.contains("/earlier/"));
        let mut found = earlier.filter(|(place, _)| place.ends_with(name));
        found
            .next()
            .map(|(_, bytes)| String::from_utf8(bytes.clone()).unwrap())
    };
    assert_eq!(kept("/favorites.json").as_deref(), Some("[3,9]"));
    assert!(kept("/tracks.json").unwrap().contains(id));

    remote.restore().unwrap();
    assert_eq!(done(&remote).await.restore_problem, None);
    assert!(phone.news.borrow().contains("[1,3,9]"));
    assert!(phone.notes.news.borrow().contains("Neck pickup"));
    assert!(phone.blocks.news.borrow().contains("Lead"));
    assert!(phone.setlists.news.borrow().contains("Encore"));
    let list = fs::read_to_string(home.0.join("tracks.json")).unwrap();
    assert!(list.contains("Blues in A"));
}

/// Start with the tracks too, as the program does.
fn start_all(home: &Home, address: SocketAddr) -> Remote {
    let access = move || Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    let favorites = starred_in(&home.0);
    Remote::start(
        Some(home.0.clone()),
        &home.0,
        favorites,
        songs_only(tracks_in(home)),
        access,
        || (),
        Calm::default(),
    )
}

/// A place for songs, and none for ideas.
fn songs_only(tracks: Tracks) -> Sounds {
    Sounds {
        tracks: Some(tracks),
        ideas: None,
    }
}

fn tracks_in(home: &Home) -> Tracks {
    Tracks::of_the_pedal(
        home.0.clone(),
        Turn::default(),
        false,
        None,
        Calm::default(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shorter_list_never_replaces_a_whole_one_there() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("twice");
    let list = |second| {
        let both = [track("00000000000000a1", "Blues"), track(second, "Rock")];
        format!(r#"{{"tracks":[{}]}}"#, both.join(","))
    };
    home.put("favorites.json", "[3,9]", 60);
    home.put("tracks.json", &list("00000000000000a2"), 60);
    let remote = start_all(&home, address);
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.copied, 2);

    // The power went. It goes again after the shorter list was written, and before anything else.
    home.put("tracks.json", &list("../x"), 40);
    drop(tracks_in(&home));
    let short = fs::read_to_string(home.0.join("tracks.json")).unwrap();
    assert!(!short.contains("Rock"));
    home.put("tracks.json", &short, 30);
    // This one can be read, but not be put aside.
    home.put("favorites.json", "", 30);
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        let mut options = fs::OpenOptions::new();
        let held = options.read(true).share_mode(1);
        held.open(home.0.join("favorites.json")).unwrap()
    };
    let remote = start_all(&home, address);
    remote.copy_now();
    assert_eq!(done(&remote).await.problem, None);
    {
        let files = storage.files.lock().unwrap();
        assert_eq!(files["/bucket/my%20pedal/favorites.json"], b"[3,9]");
        let mut earlier = files.iter().filter(|(name, _)| name.contains("/earlier/"));
        let (name, bytes) = earlier.next().unwrap();
        assert!(name.ends_with("/tracks.json") && earlier.next().is_none());
        assert!(String::from_utf8_lossy(bytes).contains("Rock"));
    }
    #[cfg(windows)]
    drop(held);
}

fn typed(id: &str, secret: &str) -> Typed {
    serde_json::from_value(serde_json::json!({ "id": id, "secret": secret })).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_typed_into_the_app_is_used_and_kept_to_itself() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("typed");
    home.put("backups/one", "one", 60);
    let start = || {
        let access = move || Access {
            keys: None,
            endpoint: Some(format!("http://{address}")),
        };
        Remote::start(
            Some(home.0.clone()),
            &home.0,
            starred_in(&home.0),
            Sounds::default(),
            access,
            || (),
            Calm::default(),
        )
    };
    let remote = start();
    remote.choose(choice("bucket")).unwrap();
    assert!(!done(&remote).await.has_keys);
    assert!(remote.take_keys(typed("AKID", "")).is_err());
    remote.take_keys(typed("AKID", "a-long-secret")).unwrap();
    let status = done(&remote).await;
    assert!(status.has_keys);
    assert_eq!(status.key_id.as_deref(), Some("AKID"));
    assert_eq!((status.problem, status.copied), (None, 1));

    // Still there after a restart, and the secret is neither shown nor copied.
    let again = start();
    let status = done(&again).await;
    assert!(status.has_keys);
    assert_eq!(status.key_id.as_deref(), Some("AKID"));
    let shown = serde_json::to_string(&status).unwrap() + &format!("{status:?}");
    assert!(!shown.contains("a-long-secret"));
    let chosen = fs::read_to_string(home.0.join("remote-storage.json")).unwrap();
    assert!(!chosen.contains("a-long-secret"));
    assert_eq!(storage.names(), ["/bucket/my%20pedal/backups/one"]);

    again.take_keys(typed("", "")).unwrap();
    let status = done(&again).await;
    assert!(!status.has_keys && status.key_id.is_none());
    assert!(!home.0.join("s3-keys.json").exists());
}

/// Everything in a folder, by its place there.
fn all_in(folder: &Path, start: &str) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let name = format!("{start}{}", entry.file_name().display());
        if entry.path().is_dir() {
            found.extend(all_in(&entry.path(), &format!("{name}/")));
        } else {
            let read = fs::read(entry.path()).unwrap();
            found.insert(name, String::from_utf8_lossy(&read).into_owned());
        }
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_missing_comes_back() {
    let storage = Storage::default();
    let address = storage.open().await;
    let there = |name: &str, text: &str| storage.put(name, text.as_bytes());
    there("favorites.json", "[3,5]");
    there("notes.json", r#"{"3":"Drop D"}"#);
    there("backups/one/backup.json", "one's index");
    there("backups/one/a%20b.hxpreset", "a preset");
    there("backups/one/a%2Bb.hxpreset", "with a plus"); // the last of a page
    there("backups/two/backup.json", "another one's");
    // Somebody else may be able to put files there too.
    there("backups/../passcode.txt", "00000000");
    there("backups/one/../../passcode.txt", "00000000");
    there("passcode.txt", "00000000");

    let home = Home::new("restored");
    fs::create_dir_all(home.0.join("backups/two")).unwrap();
    home.put("backups/two/backup.json", "changed here", 60);
    home.put("passcode.txt", "12345678", 60);
    home.put("favorites.json", "[7]", 60);
    let remote = start(&home.0, address);
    assert!(remote.restore().unwrap_err().contains("Save a bucket"));
    // It works without copying anything there.
    let off = Choice {
        enabled: false,
        ..choice("bucket")
    };
    remote.choose(off).unwrap();
    remote.restore().unwrap();
    let status = done(&remote).await;
    assert_eq!((status.restored, status.restore_problem), (Some(5), None));
    assert_eq!((status.copied, status.waiting), (3, 0));
    let mut here = all_in(&home.0, "");
    here.remove("remote-storage.json").unwrap();
    let wanted = [
        ("backups/one/a b.hxpreset", "a preset"),
        ("backups/one/a+b.hxpreset", "with a plus"),
        ("backups/one/backup.json", "one's index"),
        ("backups/two/backup.json", "changed here"),
        ("favorites.json", "[3,5,7]"),
        ("notes.json", r#"{"3":"Drop D"}"#),
        ("passcode.txt", "12345678"),
    ];
    let wanted = wanted.map(|(name, text)| (name.to_string(), text.to_string()));
    assert_eq!(here, wanted.into());

    remote.restore().unwrap();
    assert_eq!(done(&remote).await.restored, Some(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_that_goes_wrong_leaves_nothing_half() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("half");
    let remote = start(&home.0, address);
    let off = Choice {
        enabled: false,
        ..choice("bucket")
    };
    remote.choose(off).unwrap();

    *storage.refusal.lock().unwrap() = Some("AccessDenied");
    remote.restore().unwrap();
    let status = done(&remote).await;
    let problem = status.restore_problem.unwrap();
    assert!(problem.contains("may not list"), "{problem}");

    // Said to be small, but far too large, so that it breaks off on the way.
    *storage.refusal.lock().unwrap() = None;
    storage.put("backups/one/backup.json", b"one");
    storage.put("backups/one/a.hxpreset", &vec![b'x'; 33 * 1024 * 1024]);
    remote.restore().unwrap();
    let status = done(&remote).await;
    assert!(status.restored.is_none() && status.restore_problem.is_some());
    let names: Vec<_> = all_in(&home.0, "").into_keys().collect();
    assert_eq!(names, ["remote-storage.json"]);

    // Favorites that make no sense do not spoil the rest.
    storage.put("backups/one/a.hxpreset", b"small");
    storage.put("favorites.json", b"?");
    remote.restore().unwrap();
    let problem = done(&remote).await.restore_problem.unwrap();
    assert!(problem.contains("favorites is damaged"), "{problem}");
    assert_eq!(all_in(&home.0, "").len(), 3);

    // Not even the notes, which come after them.
    storage.put("notes.json", br#"{"3":"Drop D"}"#);
    remote.restore().unwrap();
    let problem = done(&remote).await.restore_problem.unwrap();
    assert!(!problem.contains("notes"), "{problem}");
    let notes = fs::read_to_string(home.0.join("notes.json")).unwrap();
    assert_eq!(notes, r#"{"3":"Drop D"}"#);
    storage.put("notes.json", b"?");
    remote.restore().unwrap();
    let problem = done(&remote).await.restore_problem.unwrap();
    assert!(
        problem.contains("favorites is damaged. The copy of the notes is"),
        "{problem}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_only_on_the_pedal_is_asked_for_first() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("asked");
    let (asked, asks) = std::sync::mpsc::channel();
    let access = move || Access {
        endpoint: Some(format!("http://{address}")),
        ..Access::default()
    };
    let keep = move || asked.send(()).unwrap();
    let remote = Remote::start(
        Some(home.0.clone()),
        &home.0,
        starred_in(&home.0),
        Sounds::default(),
        access,
        keep,
        Calm::default(),
    );
    remote.take_keys(typed("AKID", "a-long-secret")).unwrap();
    done(&remote).await;
    assert!(asks.try_recv().is_err(), "not while it is off");
    remote.choose(choice("bucket")).unwrap();
    done(&remote).await;
    assert!(asks.try_recv().is_ok());
}

/// Make every file in a folder look as if it had been there for a while.
fn let_settle(folder: &Path) {
    for entry in fs::read_dir(folder).unwrap().flatten() {
        if entry.path().is_dir() {
            let_settle(&entry.path());
        } else {
            let file = fs::File::options().write(true).open(entry.path());
            let when = SystemTime::now() - Duration::from_mins(1);
            file.unwrap().set_modified(when).unwrap();
        }
    }
}

/// Run the program itself from this folder, so that it finds its files there and not the real
/// ones. Gives whether it went well, and what it said.
async fn try_it_out(home: &Path, address: SocketAddr) -> (bool, String) {
    let program = home.join(format!("firewalker{}", std::env::consts::EXE_SUFFIX));
    if !program.exists() {
        fs::copy(env!("CARGO_BIN_EXE_firewalker"), &program).unwrap();
    }
    let temporary = home.join("temporary");
    fs::create_dir_all(&temporary).unwrap();
    let before = all_in(home, "");
    let mut command = Command::new(program);
    command
        .arg("--try-restore")
        .env("AWS_ENDPOINT_URL", format!("http://{address}"));
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, &temporary);
    }
    let ran = tokio::task::spawn_blocking(move || command.output());
    let output = ran.await.unwrap().unwrap();
    assert!(all_in(home, "") == before, "nothing here has changed");
    let left = fs::read_dir(&temporary).unwrap().count();
    assert_eq!(left, 0, "it removes its own folder");
    let said = [output.stdout, output.stderr].concat();
    let said = String::from_utf8(said).unwrap();
    for private in ["AKID", "a-long-secret", "/bucket", "my pedal"] {
        assert!(!said.contains(private), "{private}: {said}");
    }
    (output.status.success(), said)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_is_tried_out_without_changing_anything() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("tried");
    let (went_well, said) = try_it_out(&home.0, address).await;
    assert!(!went_well && said.contains("No remote storage"), "{said}");

    let preset = include_bytes!("fixtures/full-rig.hxpreset");
    let library = Library::new(home.0.join("backups"));
    let mut backup = library.begin("HX Stomp XL", Kind::Full).unwrap();
    backup.add(0, "Lead", Some(preset)).unwrap();
    backup.add(1, "Clean", Some(preset)).unwrap();
    backup.add_response(4, "Cab", &[0.5, 0.25]).unwrap();
    backup.finish().unwrap();
    library.keep(2, "Older", preset).unwrap();
    home.put("favorites.json", "[3,5]", 60);
    home.put("notes.json", r#"{"3":"Drop D"}"#, 60);
    let_settle(&home.0.join("backups"));
    let remote = start(&home.0, address);
    remote.take_keys(typed("AKID", "a-long-secret")).unwrap();
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.copied, 7);
    remote
        .choose(Choice {
            enabled: false,
            ..choice("bucket")
        })
        .unwrap();
    done(&remote).await;
    let written = *storage.written.lock().unwrap();

    // An older backup that is no longer here, and something that is not there yet.
    storage.put("backups/gone/note", b"older");
    home.put("backups/new", "new", 60);
    let (went_well, said) = try_it_out(&home.0, address).await;
    assert!(went_well, "{said}");
    for line in [
        "Backups: 1, with 2 presets, 1 impulse responses and 0 favorite blocks",
        "Copies made before saving: 1",
        "Starred presets: 2, the same as here",
        "Notes: 1, the same as here",
        "Files that are the same: 5",
        "Only on S3, and no longer here: 1",
        "Changed here, or not copied yet: 1",
        "Everything that was copied can be brought back.",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }

    // One is lost, one is damaged, and the stars are other ones.
    let find = |part: &str| {
        let mut names = storage.names().into_iter();
        names.find(|name| name.contains(part)).unwrap()
    };
    let (lost, damaged) = (find("Clean"), find("Lead"));
    let was = storage.files.lock().unwrap().clone();
    storage.files.lock().unwrap().remove(&lost);
    storage.files.lock().unwrap().insert(damaged, b"?".into());
    storage.put("favorites.json", b"[3]");
    let (went_well, said) = try_it_out(&home.0, address).await;
    assert!(!went_well, "{said}");
    for line in [
        "with 0 presets",
        "Starred presets: 1, NOT the same as here",
        "Copied once, but did not come back: 1",
        "Not the same as here: 1",
        "Cannot be read: 2",
        "01A Lead.hxpreset",
        "Not everything can be brought back",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }

    // A list of what is in a backup that makes no sense, and stars that make none either.
    *storage.files.lock().unwrap() = was;
    let index = find("backup.json");
    storage.files.lock().unwrap().insert(index, b"?".into());
    storage.put("favorites.json", b"?");
    let (went_well, said) = try_it_out(&home.0, address).await;
    assert!(!went_well && said.contains("Backups: 0"), "{said}");
    assert!(said.contains("favorites is damaged"), "{said}");
    assert!(said.contains("system/backup.json"), "{said}");

    *storage.refusal.lock().unwrap() = Some("AccessDenied");
    let (went_well, said) = try_it_out(&home.0, address).await;
    assert!(!went_well && said.contains("may not list"), "{said}");
    *storage.refusal.lock().unwrap() = None;
    storage.files.lock().unwrap().clear();
    let (went_well, said) = try_it_out(&home.0, address).await;
    assert!(
        !went_well && said.contains("There are no backups on S3"),
        "{said}"
    );
    assert_eq!(*storage.written.lock().unwrap(), written, "it only reads");
}

#[tokio::test(flavor = "multi_thread")]
async fn trying_out_a_restore_can_be_stopped() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("stopped");
    let remote = start(&home.0, address);
    let off = Choice {
        enabled: false,
        ..choice("bucket")
    };
    remote.choose(off).unwrap();
    storage.put("backups/one/backup.json", b"one");
    let access = Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    let begun = async {
        while *storage.asked.lock().unwrap() == 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    let trial = try_restore(home.0.clone(), access, begun).await;
    assert!(trial.err().unwrap().contains("Stopped"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_server_does_not_lose_what_an_earlier_one_knew() {
    let storage = Storage::default();
    let address = storage.open().await;
    let [old, new] = ["00000000000000a1", "00000000000000a3"];
    let list = format!(r#"{{"tracks":[{}]}}"#, track(old, "Old song"));
    storage.put("tracks.json", list.as_bytes());
    storage.put(&format!("tracks/{old}"), b"song1");
    storage.put("favorites.json", b"[3]");
    storage.put("notes.json", br#"{"4":"Neck pickup"}"#);
    // Folders that no server made do not push out the real ones.
    for number in 0..40 {
        storage.put(&format!("earlier/99999999999{number}/tracks.json"), b"{}");
        storage.put(&format!("earlier/9{number}/tracks.json"), b"{}");
    }

    // Somebody adds a song and a star there before thinking of the old ones.
    let home = Home::new("before-restoring");
    let list = format!(r#"{{"tracks":[{}]}}"#, track(new, "New"));
    home.put("tracks.json", &list, 60);
    home.put(&format!("tracks/{new}"), "song3", 60);
    home.put("favorites.json", "[5]", 60);
    home.put("backups/one", "one", 60);
    let here = Tracks::of_the_pedal(home.0.clone(), Turn::default(), true, None, Calm::default());
    let access = move || Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    let favorites = starred_in(&home.0);
    let songs = songs_only(here.clone());
    let remote = Remote::start(
        Some(home.0.clone()),
        &home.0,
        favorites,
        songs,
        access,
        || (),
        Calm::default(),
    );
    // What goes wrong with a backup does not put the lists aside again each time.
    *storage.refused.lock().unwrap() = Some("backups/one");
    remote.choose(choice("bucket")).unwrap();
    for _ in 0..3 {
        assert!(done(&remote).await.problem.is_some());
        tokio::time::sleep(Duration::from_millis(1100)).await; // they are called by the second
        remote.copy_now();
    }
    done(&remote).await;
    *storage.refused.lock().unwrap() = None;
    remote.copy_now();
    let status = done(&remote).await;
    assert_eq!((status.copied, status.problem), (4, None));
    let trial = try_restore(home.0.clone(), access(), std::future::pending()).await;
    assert!(trial.unwrap().went_well, "with an earlier list there too");
    let count_aside = || {
        let names = storage.names();
        names
            .iter()
            .filter(|name| name.contains("/earlier/") && !name.contains("/earlier/9"))
            .count()
    };
    assert_eq!(count_aside(), 2, "{:?}", storage.names());

    remote.restore().unwrap();
    let status = done(&remote).await;
    assert_eq!(status.restore_problem, None);
    let kept = |file: &str| fs::read_to_string(home.0.join(file)).unwrap();
    for name in ["Old song", "New"] {
        assert!(
            kept("tracks.json").contains(name),
            "{}",
            kept("tracks.json")
        );
    }
    assert_eq!(kept("favorites.json"), "[3,5]");
    assert!(kept("notes.json").contains("Neck pickup"));
    assert!(home.0.join("tracks").join(old).exists());

    // All of that is here now, so the next copies just replace what is there.
    tokio::time::sleep(Duration::from_secs(5)).await;
    remote.copy_now();
    assert_eq!(done(&remote).await.problem, None);
    assert_eq!(count_aside(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn earlier_versions_stay_on_s3_and_are_asked_about_once_they_are_back() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("versions-at-most");
    let names: Vec<_> = (1..=4)
        .map(|day| format!("backups/before saving/01A Lead 2026-01-0{day} 10.00.00.000.hxpreset"))
        .collect();
    for name in &names {
        home.put(name, name, 60);
    }
    let remote = start(&home.0, address);
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.copied, 4);
    let there = storage.names();

    let library = Library::new(home.0.join("backups"));
    library.limit_versions(Some(2)).unwrap();
    assert!(library.tidy(None));
    let left = || {
        names
            .iter()
            .filter(|name| home.0.join(name).exists())
            .count()
    };
    assert_eq!(left(), 2);
    remote.copy_now();
    assert_eq!(done(&remote).await.problem, None);
    assert_eq!(storage.names(), there, "nothing goes there");

    remote.restore().unwrap();
    assert_eq!(done(&remote).await.restore_problem, None);
    library.look_for_old();
    assert!(!library.tidy(None));
    assert_eq!(left(), 4);
    assert_eq!(library.versions_limit(), Limit::Asked(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn old_backups_go_from_s3_too_if_somebody_chose_how_many_to_keep() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("at-most");
    let put = |name: &str| {
        home.put(&format!("backups/{name}/01A Lead.hxpreset"), "one", 60);
        home.put(&format!("backups/{name}/backup.json"), "{}", 60);
    };
    let days = [
        "01 10.00.00 full system",
        "02 10.00.00 all presets",
        "03 10.00.00 before restoring",
    ];
    let days = days.map(|day| format!("2026-01-{day}"));
    for day in &days {
        put(day);
    }
    put("My own");
    home.put("backups/before saving/01A Lead.hxpreset", "one", 60);
    // Another server can have left these, or still be sending them.
    let there = |name: &str| format!("backups/{}", name.replace(' ', "%20"));
    for name in [
        "2025-12-01 10.00.00 automatic/backup.json",
        "2025-12-02 10.00.00 automatic/01A Lead.hxpreset",
    ] {
        storage.put(&there(name), b"{}");
    }
    let names = || {
        let names = storage.names().into_iter();
        let folders =
            names.filter_map(|n| Some(plain(n.split("/backups/").nth(1)?.split_once('/')?.0)));
        folders.collect::<std::collections::BTreeSet<_>>()
    };
    let remote = start(&home.0, address);
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.copied, 9);
    assert_eq!(names().len(), 7, "nothing goes unless somebody chose");

    let library = Library::new(home.0.join("backups"));
    library.keep_at_most(Some(2)).unwrap();
    let look = async |wanted: &dyn Fn(&Status) -> bool| {
        remote.copy_now();
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let status = remote.status();
            if wanted(&status) {
                return status;
            }
        }
        panic!("not in time: {:?} {:?}", remote.status(), names());
    };
    // What is still here stays there, although it is too much.
    let asked = *storage.asked.lock().unwrap();
    remote.copy_now();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        *storage.asked.lock().unwrap(),
        asked,
        "there is nothing to ask for"
    );

    // Gone here, it goes there. Without the right to, everything else goes on.
    fs::remove_dir_all(home.0.join("backups").join(&days[1])).unwrap();
    let status = look(&|status| status.may_not_delete).await;
    assert_eq!((status.problem, status.copied), (None, 9));
    assert_eq!(names().len(), 7);
    *storage.may_delete.lock().unwrap() = true;
    let status = look(&|status| status.copied == 7 && !status.may_not_delete).await;
    assert_eq!(status.problem, None);
    let mut left = vec![
        "2025-12-01 10.00.00 automatic",
        "2025-12-02 10.00.00 automatic",
    ];
    left.extend([days[0].as_str(), &days[2], "My own", "before saving"]);
    assert_eq!(names().into_iter().collect::<Vec<_>>(), left);

    // A folder that was lost takes nothing with it.
    for entry in fs::read_dir(home.0.join("backups")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            fs::remove_dir_all(path).unwrap();
        }
    }
    remote.copy_now();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(names().into_iter().collect::<Vec<_>>(), left);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_more_backups_go_from_s3_once_somebody_wants_all_again() {
    let storage = Storage::default();
    *storage.may_delete.lock().unwrap() = true;
    let address = storage.open().await;
    let home = Home::new("all-again");
    for day in 1..=9 {
        let name = format!("backups/2026-01-0{day} 10.00.00 before restoring");
        home.put(&format!("{name}/01A Lead.hxpreset"), "one", 60);
        home.put(&format!("{name}/backup.json"), "{}", 60);
    }
    let remote = start(&home.0, address);
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.copied, 18);
    fs::remove_dir_all(home.0.join("backups")).unwrap();
    let library = Library::new(home.0.join("backups"));
    library.keep_at_most(Some(2)).unwrap();
    *storage.goes_too.lock().unwrap() = Some(home.0.join("backups/.at-most"));
    remote.copy_now();
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if remote.status().copied < 18 {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The one that was going is gone whole, and no other.
    assert_eq!(remote.status().copied, 16);
    assert_eq!(storage.names().len(), 16);
}

const IDEA: &str = "0123456789abcdef";
const OLDER: &str = "00000000000000aa";

/// Put an idea into the server's folder, as if somebody recorded it a minute ago.
fn put_idea(home: &Home, id: &str, name: &str, made: u32) {
    home.put(&format!("ideas/{id}-sound.wav"), "the sound", 60);
    home.put(&format!("ideas/{id}-guitar.wav"), "guitar", 60);
    let about = format!(
        r#"{{"id":"{id}","made":{made},"preset":"01A Lead","name":"{name}","seconds":2.5}}"#
    );
    home.put(&format!("ideas/{id}.json"), &about, 60);
}

/// The names of what is there of the ideas.
fn ideas_there(storage: &Storage) -> Vec<String> {
    let names = storage.names().into_iter();
    let names = names.filter_map(|n| Some(n.split_once("/ideas/")?.1.to_string()));
    names.collect()
}

/// Let phones ask this one, and say where.
async fn serve(remote: &Remote) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = firewalker::remote::router(remote.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

/// Ask it something as the app does. Gives the status and the rest of the answer.
async fn ask(address: SocketAddr, request: &str, body: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let size = body.len();
    let request = format!(
        "{request} HTTP/1.0\r\nHost: {address}\r\nx-firewalker: 1\r\nContent-Type: application/json\r\n\
         Content-Length: {size}\r\n\r\n{body}"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (
        head.split(' ').nth(1).unwrap().parse().unwrap(),
        body.into(),
    )
}

/// Ask for something that is answered with JSON.
async fn told(address: SocketAddr, path: &str) -> serde_json::Value {
    let (status, body) = ask(address, &format!("GET {path}"), "").await;
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

/// Look for something new, and wait until that is done.
async fn copied(remote: &Remote) -> Status {
    remote.copy_now();
    done(remote).await
}

#[tokio::test(flavor = "multi_thread")]
async fn ideas_go_there_and_can_be_looked_through_and_deleted() {
    let storage = Storage::default();
    *storage.may_delete.lock().unwrap() = true;
    let home = Home::new("ideas");
    put_idea(&home, IDEA, "Riff", 20);
    put_idea(&home, OLDER, "Old", 10);
    // One that is still being recorded, and things that are no ideas.
    home.put("ideas/00000000000000bb-sound.wav", "half", 60);
    home.put("ideas/passcode.json", "{}", 60);
    let remote = start(&home.0, storage.open().await);
    let phone = serve(&remote).await;
    let (status, problem) = ask(phone, "GET /remote/ideas", "").await;
    assert!(
        status == 422 && problem.contains("Save a bucket"),
        "{problem}"
    );
    assert_eq!(told(phone, "/remote/ideas/known").await["can_look"], false);

    remote.choose(choice("bucket")).unwrap();
    assert_eq!(done(&remote).await.problem, None);
    let all = |id: &str| {
        [
            format!("{id}-guitar.wav"),
            format!("{id}-sound.wav"),
            format!("{id}.json"),
        ]
    };
    let both: Vec<_> = [all(OLDER), all(IDEA)].concat();
    assert_eq!(ideas_there(&storage), both);
    let known = told(phone, "/remote/ideas/known").await;
    assert_eq!(
        known,
        serde_json::json!({
            "can_look": true, "is_copying": true, "whole": [OLDER, IDEA], "not_copied": [],
            "partly": [], "coming": [], "problem": null
        })
    );

    // One of another server, one without words, and things that only look like ideas.
    let other = r#"{"id":"00000000000000cc","made":15,"preset":"","name":"Else","seconds":1}"#;
    storage.put("ideas/00000000000000cc.json", other.as_bytes());
    storage.put("ideas/00000000000000cc-sound.wav", b"else");
    storage.put("ideas/00000000000000dd-sound.wav", b"what is it");
    storage.put("ideas/00000000000000dd.json", other.as_bytes());
    storage.put("ideas/notes.txt", b"mine");
    for _ in 0..2 {
        let list = told(phone, "/remote/ideas").await;
        let row = |at: usize| {
            let idea = &list["ideas"][at];
            (
                idea["about"]["name"].clone(),
                idea["is_here"].clone(),
                idea["has_guitar"].clone(),
            )
        };
        assert_eq!(list["ideas"].as_array().unwrap().len(), 4);
        assert_eq!(row(0), ("Riff".into(), true.into(), true.into()));
        assert_eq!(row(1), ("Else".into(), false.into(), false.into()));
        assert_eq!(row(2), ("Old".into(), true.into(), true.into()));
        assert_eq!(
            row(3),
            (serde_json::Value::Null, false.into(), false.into())
        );
        assert!(list["ideas"][0]["bytes"].as_u64() > Some(15));
    }

    // Deleted there, it stays here, and does not go there again, also under a new name and after a restart.
    let delete = async |phone, id| {
        ask(
            phone,
            "POST /remote/ideas/delete",
            &format!(r#"{{"id":"{id}"}}"#),
        )
        .await
    };
    assert_eq!(delete(phone, IDEA).await.0, 204);
    assert_eq!(delete(phone, "../backups").await.0, 422);
    assert!(home.0.join(format!("ideas/{IDEA}-sound.wav")).exists());
    put_idea(&home, IDEA, "New name", 20);
    let remote = start(&home.0, storage.open().await);
    assert_eq!(copied(&remote).await.problem, None);
    assert!(!ideas_there(&storage).iter().any(|name| name.contains(IDEA)));

    // Deleted here, it stays there.
    for name in all(OLDER) {
        fs::remove_file(home.0.join("ideas").join(name)).unwrap();
    }
    assert_eq!(copied(&remote).await.problem, None);
    assert!(ideas_there(&storage).contains(&format!("{OLDER}-sound.wav")));
    let phone = serve(&remote).await;
    let list = told(phone, "/remote/ideas").await;
    assert_eq!(list["ideas"][1]["about"]["name"], "Old", "{list}");
    assert_eq!(list["ideas"][1]["is_here"], false);
    assert_eq!(delete(phone, OLDER).await.0, 204);
    assert_eq!(
        told(phone, "/remote/ideas/known").await["whole"],
        serde_json::json!([])
    );
    assert!(
        ideas_there(&storage).contains(&"notes.txt".into()),
        "not one of ours"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_may_not_delete_leaves_ideas_as_they_were() {
    let storage = Storage::default();
    let home = Home::new("ideas-held");
    put_idea(&home, IDEA, "Riff", 20);
    let remote = start(&home.0, storage.open().await);
    remote.choose(choice("bucket")).unwrap();
    done(&remote).await;
    let phone = serve(&remote).await;
    let wanted = format!(r#"{{"id":"{IDEA}"}}"#);
    let (status, problem) = ask(phone, "POST /remote/ideas/delete", &wanted).await;
    assert!(
        status == 422 && problem.contains("may not delete"),
        "{problem}"
    );
    assert_eq!(told(phone, "/remote/ideas/known").await["whole"][0], IDEA);
    let written = *storage.written.lock().unwrap();
    home.put(&format!("ideas/{IDEA}.json"), "{}", 30);
    copied(&remote).await;
    assert_eq!(
        *storage.written.lock().unwrap(),
        written + 1,
        "only the new name"
    );

    let foreign = "POST /remote/ideas/delete HTTP/1.0\r\nOrigin: http://evil.example\r\nX:";
    assert_eq!(ask(phone, foreign, &wanted).await.0, 403);
    *storage.refusal.lock().unwrap() = Some("AccessDenied");
    let (status, problem) = ask(phone, "GET /remote/ideas", "").await;
    assert!(
        status == 422 && problem.contains("may not list"),
        "{problem}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_while_something_plays_or_is_recorded() {
    let storage = Storage::default();
    let address = storage.open().await;
    let home = Home::new("ideas-calm");
    put_idea(&home, IDEA, "Riff", 20);
    home.put("notes.json", "{}", 60);
    let calm = Calm::default();
    let access = move || Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    let stars = starred_in(&home.0);
    let quiet = calm.clone();
    let remote = Remote::start(
        Some(home.0.clone()),
        &home.0,
        stars,
        Sounds::default(),
        access,
        || (),
        quiet,
    );
    *storage.stuck.lock().unwrap() = Some("-sound.wav");
    remote.choose(choice("bucket")).unwrap();
    for _ in 0..200 {
        if *storage.is_stuck.lock().unwrap() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(*storage.is_stuck.lock().unwrap());
    let begun = Instant::now();
    let kept = calm.keep();
    let status = done(&remote).await;
    assert!(
        begun.elapsed() < Duration::from_secs(5),
        "it does not wait for the end"
    );
    assert_eq!((status.problem, status.waiting), (None, 2));
    assert_eq!(ideas_there(&storage), [format!("{IDEA}-guitar.wav")]);
    let phone = serve(&remote).await;
    let known = told(phone, "/remote/ideas/known").await;
    assert_eq!(
        (&known["whole"][0], &known["partly"][0]),
        (&serde_json::Value::Null, &IDEA.into())
    );

    let asked = *storage.asked.lock().unwrap();
    assert_eq!(copied(&remote).await.waiting, 2);
    assert_eq!(
        *storage.asked.lock().unwrap(),
        asked,
        "S3 hears nothing of it"
    );
    *storage.stuck.lock().unwrap() = None;
    drop(kept);
    assert_eq!(copied(&remote).await.waiting, 0);
    assert_eq!(ideas_there(&storage).len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idea_that_cannot_be_copied_holds_up_nothing_else() {
    let storage = Storage::default();
    let home = Home::new("ideas-last");
    put_idea(&home, IDEA, "Riff", 20);
    home.put("setlists.json", "[]", 60);
    home.put("backups/one", "a preset", 60);
    *storage.refused.lock().unwrap() = Some("-guitar.wav");
    let remote = start(&home.0, storage.open().await);
    remote.choose(choice("bucket")).unwrap();
    let status = done(&remote).await;
    assert!(status.problem.is_some());
    assert_eq!((status.copied, ideas_there(&storage).len()), (2, 0));
}

/// A sound as it is recorded, with so many moments in it: the finished one, or the guitar.
fn recorded(is_guitar: bool, moments: u32) -> Vec<u8> {
    let (channels, bytes) = if is_guitar { (1, 3) } else { (2, 2) };
    let size = moments * u32::from(channels * bytes);
    let mut file = b"RIFF".to_vec();
    file.extend((size + 36).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    file.extend(u16::to_le_bytes(channels));
    file.extend(48_000_u32.to_le_bytes());
    file.extend((48_000 * u32::from(channels * bytes)).to_le_bytes());
    file.extend((channels * bytes).to_le_bytes());
    file.extend((bytes * 8).to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(vec![7; size as usize]);
    file
}

/// Put an idea of a second there, as if another server had copied it.
fn put_idea_there(storage: &Storage, id: &str, name: &str) {
    let about =
        format!(r#"{{"id":"{id}","made":10,"preset":"01A Lead","name":"{name}","seconds":1.0}}"#);
    storage.put(&format!("ideas/{id}-guitar.wav"), &recorded(true, 48_000));
    storage.put(&format!("ideas/{id}-sound.wav"), &recorded(false, 48_000));
    storage.put(&format!("ideas/{id}.json"), about.as_bytes());
}

/// A server that keeps ideas, and can play them.
fn start_with_ideas(home: &Home, address: SocketAddr, calm: &Calm) -> (Remote, Ideas) {
    let access = move || Access {
        keys: Some(Keys {
            id: "AKID".into(),
            secret: "the secret".into(),
        }),
        endpoint: Some(format!("http://{address}")),
    };
    let tracks = tracks_in(home);
    let turn = Turn::default();
    let ideas = Ideas::of_the_pedal(home.0.clone(), turn, tracks.clone(), calm.clone());
    let sounds = Sounds {
        tracks: Some(tracks),
        ideas: Some(ideas.clone()),
    };
    let stars = starred_in(&home.0);
    let remote = Remote::start(
        Some(home.0.clone()),
        &home.0,
        stars,
        sounds,
        access,
        || (),
        calm.clone(),
    );
    (remote, ideas)
}

/// Ask for an idea to come back, and wait until it has or cannot. Gives what the server then knows.
async fn bring_back(phone: SocketAddr, id: &str) -> serde_json::Value {
    let wanted = format!(r#"{{"id":"{id}"}}"#);
    let (status, problem) = ask(phone, "POST /remote/ideas/restore", &wanted).await;
    assert_eq!(status, 204, "{problem}");
    for _ in 0..500 {
        let known = told(phone, "/remote/ideas/known").await;
        if known["coming"].as_array().unwrap().is_empty() {
            return known;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("it never came");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idea_comes_back_to_the_server() {
    let storage = Storage::default();
    let home = Home::new("ideas-back");
    put_idea_there(&storage, IDEA, "Riff");
    let calm = Calm::default();
    let (remote, ideas) = start_with_ideas(&home, storage.open().await, &calm);
    let phone = serve(&remote).await;
    let wanted = format!(r#"{{"id":"{IDEA}"}}"#);
    let (status, problem) = ask(phone, "POST /remote/ideas/restore", &wanted).await;
    assert!(
        status == 422 && problem.contains("Save a bucket"),
        "{problem}"
    );
    // Also with copying off.
    let off = Choice {
        enabled: false,
        ..choice("bucket")
    };
    remote.choose(off).unwrap();
    let listed = ideas.clone();
    let list = move || ideas_of(&listed);
    assert_eq!(
        bring_back(phone, IDEA).await["problem"],
        serde_json::Value::Null
    );
    assert_eq!(list()[0]["name"], "Riff");
    assert_eq!(list()[0]["seconds"], 1.0);
    let sound = fs::read(home.0.join(format!("ideas/{IDEA}-sound.wav"))).unwrap();
    assert_eq!(sound, recorded(false, 48_000));
    assert!(!home.0.join("ideas.partial").exists());
    assert_eq!(
        told(phone, "/remote/ideas").await["ideas"][0]["is_here"],
        true
    );

    // It need not go there again. One that is here already stays as it is.
    remote.choose(choice("bucket")).unwrap();
    assert_eq!(copied(&remote).await.problem, None);
    let of_ideas = || ideas_there(&storage).len();
    assert_eq!((*storage.written.lock().unwrap(), of_ideas()), (0, 3));
    bring_back(phone, IDEA).await;
    assert_eq!(list().len(), 1);

    // What is not there or makes no sense does not come, and says why. One without words comes without a name.
    storage.put("ideas/00000000000000bb-guitar.wav", &recorded(true, 48_000));
    storage.put(
        "ideas/00000000000000cc-sound.wav",
        b"no sound at all, but something else",
    );
    storage.put("ideas/00000000000000dd-sound.wav", &recorded(false, 48_000));
    storage.put("ideas/00000000000000dd.json", b"{");
    for (id, why) in [
        ("00000000000000ee", "no longer on S3"),
        ("00000000000000bb", "not on S3"),
        ("00000000000000cc", "damaged"),
    ] {
        let known = bring_back(phone, id).await;
        let problem = known["problem"].as_str().unwrap();
        assert!(problem.contains(why), "{problem}");
        assert_eq!(list().len(), 1);
    }
    bring_back(phone, "00000000000000dd").await;
    assert_eq!(list()[1]["name"], serde_json::Value::Null);
    let evil = r#"{"id":"../backups"}"#;
    assert_eq!(ask(phone, "POST /remote/ideas/restore", evil).await.0, 422);
    let foreign = "POST /remote/ideas/restore HTTP/1.0\r\nOrigin: http://evil.example\r\nX:";
    assert_eq!(ask(phone, foreign, &wanted).await.0, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idea_that_was_deleted_there_once_is_copied_again() {
    let storage = Storage::default();
    *storage.may_delete.lock().unwrap() = true;
    let home = Home::new("ideas-again");
    put_idea_there(&storage, IDEA, "Riff");
    let calm = Calm::default();
    let (remote, ideas) = start_with_ideas(&home, storage.open().await, &calm);
    let phone = serve(&remote).await;
    // With copying off, nothing looks what is left there.
    let off = Choice {
        enabled: false,
        ..choice("bucket")
    };
    remote.choose(off).unwrap();
    let wanted = format!(r#"{{"id":"{IDEA}"}}"#);
    let deleted = ask(phone, "POST /remote/ideas/delete", &wanted).await;
    assert_eq!(deleted.0, 204, "{}", deleted.1);
    assert_eq!(ideas_there(&storage).len(), 0);
    put_idea_there(&storage, IDEA, "Riff");
    bring_back(phone, IDEA).await;
    assert_eq!(ideas_of(&ideas).len(), 1);

    remote.choose(choice("bucket")).unwrap();
    assert_eq!(copied(&remote).await.problem, None);
    let about = format!("ideas/{IDEA}.json");
    let of_here = fs::read_to_string(home.0.join(&about)).unwrap();
    fs::write(home.0.join(&about), of_here.replace("Riff", "New name")).unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let files = storage.files.lock().unwrap().clone();
        let has_it = |(name, text): (&String, &Vec<u8>)| {
            name.ends_with(&about) && String::from_utf8_lossy(text).contains("New name")
        };
        if files.iter().any(has_it) {
            break;
        }
        assert!(Instant::now() < end, "the new name does not go there");
        copied(&remote).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn not_any_number_of_ideas_can_be_on_their_way() {
    let storage = Storage::default();
    let home = Home::new("ideas-many");
    let calm = Calm::default();
    let (remote, _ideas) = start_with_ideas(&home, storage.open().await, &calm);
    let phone = serve(&remote).await;
    remote.choose(choice("bucket")).unwrap();
    done(&remote).await;
    let playing = calm.keep();
    let want = async |number: usize| {
        let body = format!(r#"{{"id":"{number:016x}"}}"#);
        ask(phone, "POST /remote/ideas/restore", &body).await
    };
    for number in 0..100 {
        assert_eq!(want(number).await.0, 204);
    }
    let (status, problem) = want(100).await;
    assert!(status == 422 && problem.contains("already"), "{problem}");
    assert_eq!(want(99).await.0, 204, "that one is among them");
    // If S3 cannot be reached, the others are not tried in vain.
    *storage.refusal.lock().unwrap() = Some("SlowDown");
    drop(playing);
    let end = Instant::now() + Duration::from_secs(20);
    while told(phone, "/remote/ideas/known").await["coming"] != serde_json::json!([]) {
        assert!(Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(*storage.asked.lock().unwrap() < 20);
}

/// The ideas that the phones see.
fn ideas_of(ideas: &Ideas) -> Vec<serde_json::Value> {
    let list: serde_json::Value = serde_json::from_str(&ideas.list()).unwrap();
    list["ideas"].as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idea_waits_to_come_back_while_something_plays() {
    let storage = Storage::default();
    let home = Home::new("ideas-patient");
    put_idea_there(&storage, IDEA, "Riff");
    put_idea_there(&storage, OLDER, "Old");
    let calm = Calm::default();
    let (remote, ideas) = start_with_ideas(&home, storage.open().await, &calm);
    remote.choose(choice("bucket")).unwrap();
    done(&remote).await;
    let phone = serve(&remote).await;
    *storage.stuck.lock().unwrap() = Some("-sound.wav");
    for id in [IDEA, OLDER, IDEA] {
        let wanted = format!(r#"{{"id":"{id}"}}"#);
        assert_eq!(
            ask(phone, "POST /remote/ideas/restore", &wanted).await.0,
            204
        );
    }
    for _ in 0..200 {
        if *storage.is_stuck.lock().unwrap() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(*storage.is_stuck.lock().unwrap());
    let kept = calm.keep();
    tokio::time::sleep(Duration::from_millis(700)).await;
    *storage.stuck.lock().unwrap() = None;
    let asked = *storage.asked.lock().unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(
        *storage.asked.lock().unwrap(),
        asked,
        "S3 hears nothing of it"
    );
    let known = told(phone, "/remote/ideas/known").await;
    assert_eq!(known["coming"], serde_json::json!([IDEA, OLDER]));
    assert_eq!(ideas_of(&ideas).len(), 0);
    drop(kept);
    let known = bring_back(phone, OLDER).await;
    assert_eq!(known["problem"], serde_json::Value::Null);
    assert_eq!(ideas_of(&ideas).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_bucket_ends_what_was_on_its_way() {
    let storage = Storage::default();
    let home = Home::new("ideas-elsewhere");
    put_idea_there(&storage, IDEA, "Riff");
    let calm = Calm::default();
    let (remote, ideas) = start_with_ideas(&home, storage.open().await, &calm);
    remote.choose(choice("bucket")).unwrap();
    let phone = serve(&remote).await;
    let kept = calm.keep();
    let wanted = format!(r#"{{"id":"{IDEA}"}}"#);
    assert_eq!(
        ask(phone, "POST /remote/ideas/restore", &wanted).await.0,
        204
    );
    remote.choose(choice("other")).unwrap();
    drop(kept);
    done(&remote).await;
    let known = told(phone, "/remote/ideas/known").await;
    assert_eq!(known["coming"], serde_json::json!([]));
    assert_eq!(ideas_of(&ideas).len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_brings_the_ideas_back_too() {
    let storage = Storage::default();
    let home = Home::new("ideas-all");
    put_idea_there(&storage, IDEA, "Riff");
    put_idea_there(&storage, OLDER, "Old");
    let calm = Calm::default();
    let (remote, ideas) = start_with_ideas(&home, storage.open().await, &calm);
    remote.choose(choice("bucket")).unwrap();
    done(&remote).await;
    bring_back(serve(&remote).await, OLDER).await;
    remote.restore().unwrap();
    let status = done(&remote).await;
    assert_eq!((status.restored, status.restore_problem), (Some(3), None));
    assert_eq!(ideas_of(&ideas).len(), 2);
    assert_eq!(*storage.written.lock().unwrap(), 0, "none goes back there");

    // One that is damaged holds up nothing else.
    storage.put("ideas/00000000000000cc-sound.wav", b"something else");
    put_idea_there(&storage, "00000000000000dd", "Last");
    remote.restore().unwrap();
    let problem = done(&remote).await.restore_problem.unwrap();
    assert!(problem.contains("Some of the ideas"), "{problem}");
    assert_eq!(ideas_of(&ideas).len(), 3);

    // Neither does one that S3 does not give away.
    put_idea_there(&storage, "00000000000000ee", "Another");
    put_idea_there(&storage, "00000000000000ff", "Archived");
    *storage.kept_back.lock().unwrap() = Some("00000000000000ff");
    remote.restore().unwrap();
    let problem = done(&remote).await.restore_problem.unwrap();
    assert!(problem.contains("Some of the ideas"), "{problem}");
    assert_eq!(ideas_of(&ideas).len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn whether_a_copy_is_there_is_looked_up() {
    let storage = Storage::default();
    *storage.may_delete.lock().unwrap() = true;
    let home = Home::new("ideas-looked-up");
    put_idea(&home, IDEA, "Riff", 20);
    let remote = start(&home.0, storage.open().await);
    remote.choose(choice("bucket")).unwrap();
    done(&remote).await;
    let phone = serve(&remote).await;
    let address = format!("/remote/ideas/{IDEA}");
    let whole = serde_json::json!({ "is_there": true, "is_whole": true });
    assert_eq!(told(phone, &address).await, whole);

    // Somebody else deleted a part of it. Then all of it. Each time it goes there again.
    let forget = |kind: &str| {
        let mut files = storage.files.lock().unwrap();
        files.retain(|name, _| !name.contains(kind));
    };
    for (kind, is_there) in [("-sound.wav", true), (IDEA, false)] {
        forget(kind);
        assert_eq!(copied(&remote).await.problem, None);
        let known = told(phone, "/remote/ideas/known").await;
        assert_eq!(known["whole"][0], IDEA, "nobody told it");
        let found = serde_json::json!({ "is_there": is_there, "is_whole": false });
        assert_eq!(told(phone, &address).await, found);
        copied(&remote).await;
        assert_eq!(told(phone, &address).await, whole);
    }
    storage.put(&format!("ideas/{IDEA}-sound.wav"), b"short");
    assert_eq!(told(phone, &address).await["is_whole"], false);
    assert_eq!(ask(phone, "GET /remote/ideas/passcode", "").await.0, 422);

    // While S3 takes long to delete it, its files are still listed.
    forget(IDEA);
    assert_eq!(told(phone, &address).await["is_there"], false);
    copied(&remote).await;
    assert_eq!(told(phone, &address).await, whole);
    *storage.slow.lock().unwrap() = true;
    let wanted = format!(r#"{{"id":"{IDEA}"}}"#);
    let asked_to = wanted.clone();
    let going =
        tokio::spawn(async move { ask(phone, "POST /remote/ideas/delete", &asked_to).await.0 });
    while !*storage.is_stuck.lock().unwrap() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let found = serde_json::json!({ "is_there": true, "is_whole": false });
    assert_eq!(told(phone, &address).await, found);
    *storage.slow.lock().unwrap() = false;
    assert_eq!(going.await.unwrap(), 204);

    // Deleting once more, when that fails, does not bring it back there.
    let delete = "POST /remote/ideas/delete";
    assert_eq!(ask(phone, delete, &wanted).await.0, 204);
    *storage.refusal.lock().unwrap() = Some("SlowDown");
    assert_eq!(ask(phone, delete, &wanted).await.0, 422);
    assert_eq!(ask(phone, &format!("GET {address}"), "").await.0, 422);
    *storage.refusal.lock().unwrap() = None;
    assert_eq!(copied(&remote).await.problem, None);
    assert_eq!(ideas_there(&storage).len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_small_file_hides_no_other() {
    let storage = Storage::default();
    let home = Home::new("ideas-bad");
    let remote = start(&home.0, storage.open().await);
    remote.choose(choice("bucket")).unwrap();
    put_idea_there(&storage, IDEA, "Riff");
    put_idea_there(&storage, "00000000000000ab", "Else");
    storage.put("ideas/00000000000000aa.json", &[b' '; 5000]);
    storage.put("ideas/00000000000000ac.json", b"{}\n#status 200 0\n{}");
    let list = told(serve(&remote).await, "/remote/ideas").await;
    let list = list["ideas"].as_array().unwrap();
    let names: Vec<_> = list
        .iter()
        .filter_map(|i| i["about"]["name"].as_str())
        .collect();
    assert_eq!((list.len(), names.len()), (4, 2), "{names:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_problem_stays_while_copying_waits() {
    let storage = Storage::default();
    let home = Home::new("ideas-problem");
    put_idea(&home, IDEA, "Riff", 20);
    let calm = Calm::default();
    let (remote, _ideas) = start_with_ideas(&home, storage.open().await, &calm);
    *storage.refused.lock().unwrap() = Some("ideas");
    remote.choose(choice("bucket")).unwrap();
    assert!(done(&remote).await.problem.is_some());
    let kept = calm.keep();
    assert!(
        copied(&remote).await.problem.is_some(),
        "nothing was solved"
    );
    *storage.refused.lock().unwrap() = None;
    drop(kept);
    assert_eq!(copied(&remote).await.problem, None);
}
