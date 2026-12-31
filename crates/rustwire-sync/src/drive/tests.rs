//! Run the real browser callback, grant exchange and Drive request builders
//! against loopback only. Never open a browser or read real credentials.
use super::*;
use serde_json::json;
use std::{net::SocketAddr, thread};

fn begin() -> GoogleLogin {
    GoogleLogin::begin(
        "123-example.apps.googleusercontent.com".into(),
        "test-only".into(),
    )
    .unwrap()
}
fn browser_request(addr: SocketAddr, query: &str) -> TcpStream {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .write_all(
            format!("GET /?{query} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    stream
}
fn response(stream: TcpStream) -> String {
    let mut stream = BufReader::new(stream);
    let mut text = String::new();
    while !text.ends_with("\r\n\r\n") {
        assert!(stream.read_line(&mut text).unwrap() > 0);
    }
    let n: usize = text
        .lines()
        .find_map(|s| s.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    let mut bytes = vec![0; n];
    stream.read_exact(&mut bytes).unwrap();
    text.push_str(std::str::from_utf8(&bytes).unwrap());
    text
}
#[test]
fn client_config_only_accepts_desktop_and_cannot_redirect_tokens() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("client.json");
    let client = json!({"client_id":"123-sample.apps.googleusercontent.com","client_secret":"demo","token_uri":"https://invalid.test/","auth_uri":"https://invalid.test/","redirect_uris":["https://invalid.test/"]});
    std::fs::write(&file, json!({"web":client}).to_string())?;
    assert!(GoogleLogin::read_client(&file).is_err());
    std::fs::write(&file, json!({"installed":client}).to_string())?;
    let (id, secret) = GoogleLogin::read_client(&file)?;
    let login = GoogleLogin::begin(id, secret)?;
    assert!(login.authorization_url().starts_with(AUTH));
    assert!(login.redirect.starts_with("http://127.0.0.1:"));
    assert!(!login.authorization_url().contains("invalid.test"));
    let addr = login.listener.local_addr()?;
    let q = format!("state={}&error=access_denied", login.state);
    let peer = thread::spawn(move || response(browser_request(addr, &q)));
    let error = login.wait(&AtomicBool::new(false)).unwrap_err();
    assert_eq!(error.to_string(), DENIED);
    assert!(peer.join().unwrap().contains("cancelled"));
    Ok(())
}

#[test]
fn desktop_login_uses_pkce_exact_state_and_only_appdata() {
    assert!(GoogleLogin::begin("https://bad.invalid".into(), String::new()).is_err());
    let login = begin();
    let url = Url::parse(&login.authorization_url()).unwrap();
    let params = url.query_pairs().collect::<BTreeMap<_, _>>();
    assert_eq!(url.host_str(), Some("accounts.google.com"));
    assert_eq!(params["scope"], SCOPE);
    assert_eq!(params["code_challenge_method"], "S256");
    assert_eq!(
        params["code_challenge"],
        BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(login.verifier.as_bytes()))
    );
    assert!(!url.as_str().contains("test-only") && !url.as_str().contains("code_verifier"));
    assert_ne!(begin().state, login.state);
    let addr = login.listener.local_addr().unwrap();
    assert_eq!(params["redirect_uri"], format!("http://{addr}/"));
    let state = login.state.clone();
    // Verify each rejection separately: a successful callback ends the
    // listener, and simultaneous connections need not arrive in order.
    login.listener.set_nonblocking(false).unwrap();
    for query in [
        "state=wrong&code=bad".to_owned(),
        format!("state={state}&code=a&code=b"),
    ] {
        let _browser = browser_request(addr, &query);
        let (socket, _) = login.listener.accept().unwrap();
        assert_eq!(login.callback(&socket).unwrap(), None);
    }
    login.listener.set_nonblocking(true).unwrap();
    let q = format!("state={state}&code=abc%2Bxyz");
    let valid = thread::spawn(move || response(browser_request(addr, &q)));
    let code = login.wait(&AtomicBool::new(false)).unwrap();
    assert_eq!(code.as_str(), "abc+xyz");
    let ok = valid.join().unwrap();
    assert!(ok.starts_with("HTTP/1.1 200") && !ok.contains(&state));
    assert!(begin().wait(&AtomicBool::new(true)).is_err());
}

#[derive(Default)]
struct Fixture {
    counter: u64,
    files: BTreeMap<String, (String, Vec<u8>)>,
    refresh: usize,
    grants: usize,
    probes: usize,
    exact_lookups: usize,
}
type Database = Arc<Mutex<Fixture>>;
fn handle(r: &mut BufReader<TcpStream>, db: &Database) -> Result<bool> {
    let mut line = String::new();
    match r.read_line(&mut line) {
        Ok(0) => return Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => return Ok(false),
        other => {
            other?;
        }
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap();
    let url = Url::parse("http://127.0.0.1/")?.join(parts.next().unwrap())?;
    let query = url.query_pairs().collect::<BTreeMap<_, _>>();
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        r.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let mut body = vec![
        0;
        headers
            .get("content-length")
            .map(|s| s.parse().unwrap())
            .unwrap_or(0usize)
    ];
    r.read_exact(&mut body)?;
    let mut state = db.lock().unwrap();
    let mut status = "200 OK";
    if url.path() != "/token" {
        assert_eq!(headers["authorization"], "Bearer test-access");
    }
    let data = match (method, url.path()) {
        ("POST", "/token") => {
            let form = url::form_urlencoded::parse(&body).collect::<BTreeMap<_, _>>();
            assert_eq!(form["client_secret"], "test-only");
            if form["grant_type"] == "authorization_code" {
                assert_eq!(form["code"], "synthetic-code");
                assert!(form["code_verifier"].len() >= 43);
                assert!(form["redirect_uri"].starts_with("http://127.0.0.1:"));
                state.grants += 1;
            } else {
                assert_eq!(form["refresh_token"], "test-refresh");
                state.refresh += 1;
            }
            json!({"access_token":"test-access","refresh_token":"test-refresh","expires_in":3600,"token_type":"Bearer","scope":SCOPE}).to_string().into_bytes()
        }
        ("GET", "/drive/v3/files/generateIds") => {
            assert_eq!(query["space"], "appDataFolder");
            state.counter += 1;
            json!({"ids":[format!("file_{}",state.counter)]})
                .to_string()
                .into_bytes()
        }
        ("GET", "/drive/v3/files") => {
            assert_eq!(query["spaces"], "appDataFolder");
            let q = &query["q"];
            if q.starts_with("name =") {
                state.exact_lookups += 1;
            }
            let name = q.split('\'').nth(1).unwrap();
            let start: usize = query.get("pageToken").map_or(0, |n| n.parse().unwrap());
            let files = state
                .files
                .iter()
                .filter(|(_, v)| {
                    if q.starts_with("name =") {
                        v.0 == name
                    } else {
                        v.0.starts_with(name)
                    }
                })
                .map(|(id, (name, _))| json!({"id":id,"name":name}))
                .collect::<Vec<_>>();
            let next = (files.len() > start + 2).then(|| (start + 2).to_string());
            json!({"files":files.into_iter().skip(start).take(2).collect::<Vec<_>>(),"nextPageToken":next}).to_string().into_bytes()
        }
        ("POST", "/upload/drive/v3/files") => {
            assert_eq!(query["uploadType"], "multipart");
            let boundary = headers["content-type"]
                .strip_prefix("multipart/related; boundary=")
                .unwrap();
            let split = |s: &[u8]| s.windows(4).position(|b| b == b"\r\n\r\n").unwrap() + 4;
            let first = split(&body);
            let second = first + body[first..].windows(2).position(|b| b == b"\r\n").unwrap();
            let meta: serde_json::Value = serde_json::from_slice(&body[first..second])?;
            assert_eq!(meta["parents"], json!(["appDataFolder"]));
            let id = meta["id"].as_str().unwrap().to_owned();
            let name = meta["name"].as_str().unwrap().to_owned();
            let bytes = body[second + split(&body[second..])..]
                .strip_suffix(format!("\r\n--{boundary}--\r\n").as_bytes())
                .unwrap();
            assert!(!bytes.windows(11).any(|v| v == b"Browser.exe"));
            assert!(
                state
                    .files
                    .insert(id.clone(), (name, bytes.to_vec()))
                    .is_none()
            );
            json!({"id":id}).to_string().into_bytes()
        }
        ("GET", path) => {
            assert_eq!(query["alt"], "media");
            state.files[path.strip_prefix("/drive/v3/files/").unwrap()]
                .1
                .clone()
        }
        ("DELETE", path) => {
            let id = path.strip_prefix("/drive/v3/files/").unwrap();
            assert!(state.files[id].0.starts_with("rwprobe-"));
            state.files.remove(id);
            state.probes += 1;
            status = "204 No Content";
            vec![]
        }
        _ => panic!("unexpected method"),
    };
    drop(state);
    let mut response = format!(
        "HTTP/1.1 {status}\r\nConnection: keep-alive\r\nContent-Length: {}\r\n\r\n",
        data.len()
    )
    .into_bytes();
    response.extend_from_slice(&data);
    r.get_mut().write_all(&response)?;
    Ok(true)
}

#[test]
fn drive_refresh_paginate_probe_and_encrypted_history() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let SocketAddr::V4(addr) = listener.local_addr()? else {
        unreachable!()
    };
    let db = Database::default();
    let server = db.clone();
    let done = Arc::new(AtomicBool::new(false));
    let quit = done.clone();
    let task = thread::spawn(move || {
        let mut threads = Vec::new();
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            if quit.load(Ordering::Acquire) {
                break;
            }
            let state = server.clone();
            let stopped = quit.clone();
            threads.push(thread::spawn(move || {
                crate::tests::serve_peer(stream, &stopped, |reader| handle(reader, &state))
                    .unwrap();
            }));
        }
        for t in threads {
            t.join().unwrap();
        }
    });
    let result = (|| -> Result<()> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let auth =
            rt.block_on(begin().redeem("synthetic-code", &format!("http://{addr}/token"), &done))?;
        let serialized = serde_json::to_string(&auth)?;
        assert!(!serialized.contains("test-access") && !serialized.contains("synthetic-code"));
        let mut target: Target = serde_json::from_str(&serialized)?;
        target.google.as_mut().unwrap().fixture = Some(addr);
        let tmp = tempfile::tempdir()?;
        crate::tests::roundtrip(tmp.path(), target.clone())?;
        let drive = Drive::new(
            crate::transport::http_client()?,
            target.google.take().unwrap(),
        );
        let key = rt
            .block_on(drive.list())?
            .into_iter()
            .find(|k| k.starts_with("c-"))
            .unwrap();
        let before = db.lock().unwrap().exact_lookups;
        assert!(!rt.block_on(drive.get(&key))?.is_empty());
        assert_eq!(db.lock().unwrap().exact_lookups, before);
        assert!(rt.block_on(drive.create(&key, b"duplicate")).is_err());
        assert!(db.lock().unwrap().exact_lookups > before);
        Ok(())
    })();
    done.store(true, Ordering::Release);
    drop(TcpStream::connect(addr)?);
    task.join().unwrap();
    result?;
    let state = db.lock().unwrap();
    assert_eq!(state.grants, 1);
    assert!(state.refresh >= 1 && state.probes >= 2);
    assert!(
        state
            .files
            .values()
            .all(|(n, _)| n.starts_with("rwm-") || n.starts_with("rwb-"))
    );
    Ok(())
}
