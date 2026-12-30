//! Another install's `tj`, of a build from before the store was updated, as far as a newer `tj`
//! meets it. `older_runtime runtime <socket>`, run in the state folder, is its background
//! runtime: it holds the runtime's and the poller's locks, answers every greeting, refuses every
//! hold because its store is sealed, and never leaves by itself. `older_runtime session <socket>`
//! is a session of that install, connected to it, which stays open once it has gone.

use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    process, thread,
    time::Duration,
};

fn locked(name: &str) -> fs::File {
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(name)
        .unwrap();
    file.lock().unwrap();
    file
}

fn serve(stream: UnixStream) {
    for line in BufReader::new(&stream).lines() {
        let Ok(line) = line else { return };
        let answer = if line.contains("\"hello\"") {
            format!(
                r#"{{"hello":{{"protocol":2,"build":"0.1.0","process":{}}}}}"#,
                process::id()
            )
        } else {
            r#"{"refused":{"refusal":{"unavailable":{"cause":"store.sqlite3 is from a newer build of tj"}}}}"#.to_owned()
        };
        if writeln!(&stream, "{answer}").is_err() {
            return;
        }
    }
}

fn main() {
    let arguments: Vec<String> = env::args().collect();
    let [_, role, socket] = &arguments[..] else {
        panic!("{arguments:?}");
    };
    if role == "session" {
        let mut stream = UnixStream::connect(socket).unwrap();
        writeln!(
            stream,
            r#"{{"hello":{{"protocol":2,"build":"0.1.0","session":null}}}}"#
        )
        .unwrap();
        BufReader::new(&stream)
            .read_line(&mut String::new())
            .unwrap();
        println!("connected");
        thread::sleep(Duration::from_secs(600));
        return;
    }
    let mut runtime = locked("store-runtime.lock");
    let _poller = locked("store-poller.lock");
    // The one before it was killed, which leaves the file.
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    runtime.set_len(0).unwrap();
    runtime.write_all(socket.as_bytes()).unwrap();
    println!("listening");
    for stream in listener.incoming() {
        let stream = stream.unwrap();
        thread::spawn(move || serve(stream));
    }
}
