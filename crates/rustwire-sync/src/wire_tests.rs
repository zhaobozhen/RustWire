//! Exercise both real protocol clients against a synthetic loopback-only object store.
//! Only this cfg(test) binary accepts HTTP on 127.0.0.1.
use super::*;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
};
fn respond(
    r: &mut BufReader<TcpStream>,
    backend: Backend,
    store: &Mutex<BTreeMap<String, Vec<u8>>>,
) -> Result<bool> {
    let mut request = String::new();
    match r.read_line(&mut request) {
        Ok(0) => return Ok(false),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ) =>
        {
            return Ok(false);
        }
        other => {
            other?;
        }
    }
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap();
    let path = parts.next().unwrap();
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h)?;
        if h.trim().is_empty() {
            break;
        }
        let (k, v) = h.split_once(':').unwrap();
        headers.insert(k.to_ascii_lowercase(), v.trim().to_string());
    }
    let auth = &headers["authorization"];
    let bucket = backend == Backend::S3;
    assert!(if bucket {
        auth.starts_with("AWS4-HMAC-SHA256 ")
    } else {
        auth.starts_with("Basic ")
    });
    let n = headers
        .get("content-length")
        .map(|v| v.parse().unwrap())
        .unwrap_or(0usize);
    let mut body = vec![0; n];
    r.read_exact(&mut body)?;
    if headers
        .get("transfer-encoding")
        .is_some_and(|v| v == "chunked")
    {
        loop {
            let mut line = String::new();
            r.read_line(&mut line)?;
            let size = usize::from_str_radix(line.trim(), 16)?;
            let start = body.len();
            body.resize(start + size, 0);
            r.read_exact(&mut body[start..])?;
            r.read_exact(&mut [0; 2])?;
            if size == 0 {
                break;
            }
        }
    }
    let mut files = store.lock().unwrap();
    let key = path
        .split('?')
        .next()
        .unwrap()
        .trim_start_matches('/')
        .trim_start_matches("testbucket/")
        .trim_start_matches("rw/");
    let mut data = Vec::new();
    let status = match method {
        "PROPFIND" => {
            let mut xml = String::from(
                r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/rw/</d:href></d:response>"#,
            );
            for id in files.keys().filter(|k| !k.contains('/')) {
                xml += &format!("<d:response><d:href>/rw/{id}</d:href></d:response>");
            }
            xml += "</d:multistatus>";
            data = xml.into_bytes();
            "207 Multi-Status"
        }
        "GET" if bucket && path.contains("list-type=") => {
            let mut xml = String::from(
                r#"<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>testbucket</Name><Prefix>rw/</Prefix><IsTruncated>false</IsTruncated>"#,
            );
            for (id, bytes) in files.iter().filter(|(k, _)| !k.contains('/')) {
                xml += &format!(
                    "<Contents><Key>rw/{id}</Key><LastModified>2025-01-01T00:00:00Z</LastModified><ETag>\"fixture\"</ETag><Size>{}</Size></Contents>",
                    bytes.len()
                );
            }
            xml += "</ListBucketResult>";
            data = xml.into_bytes();
            "200 OK"
        }
        "MKCOL" => "201 Created",
        "PUT" => {
            assert_eq!(headers.get("if-none-match").map(String::as_str), Some("*"));
            if files.contains_key(key) {
                "412 Precondition Failed"
            } else {
                files.insert(key.to_string(), body);
                "200 OK"
            }
        }
        "DELETE" => {
            assert!(key.starts_with("probe-"));
            files.remove(key);
            "204 No Content"
        }
        "GET" | "HEAD" => {
            if let Some(bytes) = files.get(key) {
                data = bytes.clone();
                "200 OK"
            } else {
                "404 Not Found"
            }
        }
        _ => panic!("unexpected transport operation"),
    };
    drop(files);
    let mut response=format!("HTTP/1.1 {status}\r\nConnection: keep-alive\r\nETag: \"fixture\"\r\nContent-Type: application/xml\r\nContent-Length: {}\r\n\r\n",data.len()).into_bytes();
    if method != "HEAD" {
        response.extend_from_slice(&data);
    }
    r.get_mut().write_all(&response)?;
    Ok(true)
}
fn exercise(backend: Backend) -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let mut target = Target::new(backend, format!("http://{address}"));
    target.region = "us-east-1".into();
    target.bucket = "testbucket".into();
    target.prefix = "rw".into();
    if backend == Backend::WebDav {
        target.location.push_str("/rw/");
    }
    target.user = "synthetic".into();
    target.password = "sample-token".into();
    let done = Arc::new(AtomicBool::new(false));
    let quit = done.clone();
    let thread = std::thread::spawn(move || {
        let files = Arc::new(Mutex::new(BTreeMap::new()));
        let mut peers = vec![];
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            if quit.load(Ordering::Acquire) {
                break;
            }
            let store = files.clone();
            let stopped = quit.clone();
            peers.push(std::thread::spawn(move || {
                super::serve_peer(stream, &stopped, |reader| respond(reader, backend, &store))
                    .unwrap();
            }));
        }
        for peer in peers {
            peer.join().unwrap();
        }
        files.lock().unwrap().len()
    });
    let dir = tempfile::tempdir()?;
    let result = roundtrip(dir.path(), target);
    done.store(true, Ordering::Release);
    drop(TcpStream::connect(address)?);
    let count = thread.join().unwrap();
    result?;
    assert!(count > 3);
    Ok(())
}

#[test]
fn webdav_conditional_put_and_remote_queries() -> Result<()> {
    exercise(Backend::WebDav)
}
#[test]
fn s3_signed_conditional_put_and_remote_queries() -> Result<()> {
    exercise(Backend::S3)
}
