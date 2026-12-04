//! Writes to SoundCloud (likes, reposts, follows) made from inside a real web page.
//!
//! SoundCloud's bot protection (DataDome) accepts those requests only from a
//! browser it trusts, and the trust is tied to the browser itself, so they cannot
//! be replayed from plain HTTP. This helper runs soundcloud.com in a hidden web
//! view with a profile of its own and calls `fetch` there. Only when DataDome
//! asks a person to slide a puzzle does the window show up, once, to be solved by hand.
//!
//! The parent talks to it over stdin and stdout, one JSON object per line.
//! The first stdin line is the `oauth_token`; every other one is a request,
//! `{"id", "method", "url", "body"}` (the body is optional JSON), answered by `{"id", "status", "body"}`.

use std::{
    collections::VecDeque,
    io::{BufRead, Write},
    path::PathBuf,
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::unix::WindowExtUnix,
    window::WindowBuilder,
};
use wry::{PageLoadEvent, WebContext, WebViewBuilder, WebViewBuilderExtUnix};

/// How long a person gets to solve the puzzle: this many tries, two seconds apart.
const CHALLENGE_TRIES: u32 = 150;

/// The command line flag that makes the program run [`run`] instead of the app.
/// The site's own GraphQL endpoint, for what has no REST route.
const GRAPH: &str = "https://graph.soundcloud.com/graphql";

pub const FLAG: &str = "--sc-webview";

enum Msg {
    Request(Value),
    Answer(Value),
    Retry(u64),
    Loaded,
}

struct Pending {
    id: u64,
    method: String,
    url: String,
    body: Option<String>,
    tries: u32,
    challenged: bool,
}

/// Runs until the parent closes stdin. `profile` keeps the cookies between runs.
pub fn run(profile: PathBuf) -> ! {
    let mut token = String::new();
    std::io::stdin().lock().read_line(&mut token).expect("no token");
    let token = token.trim().to_owned();

    let events = EventLoopBuilder::<Msg>::with_user_event().build();
    let proxy = events.create_proxy();
    let window = WindowBuilder::new()
        .with_title("SoundCloud: verification")
        .with_inner_size(LogicalSize::new(900.0, 700.0))
        .with_visible(false)
        .build(&events)
        .expect("window");

    let signed_in = format!(
        "if(location.hostname.endsWith('soundcloud.com')&&!document.cookie.includes('oauth_token=')){{\
         document.cookie='oauth_token={token}; domain=.soundcloud.com; path=/; secure; max-age=31536000';\
         location.reload()}}"
    );
    let (answers, loaded) = (proxy.clone(), proxy.clone());
    let mut context = WebContext::new(Some(profile));
    let view = WebViewBuilder::with_web_context(&mut context)
        .with_url("https://soundcloud.com/discover")
        .with_initialization_script(&signed_in)
        .with_ipc_handler(move |request| {
            if let Ok(answer) = serde_json::from_str(request.body()) {
                let _ = answers.send_event(Msg::Answer(answer));
            }
        })
        .with_on_page_load_handler(move |event, url| {
            // Right after signing in the page reloads itself once.
            if matches!(event, PageLoadEvent::Finished) && url.starts_with("https://soundcloud.com/") {
                let _ = loaded.send_event(Msg::Loaded);
            }
        })
        .build_gtk(window.default_vbox().expect("gtk box"))
        .expect("web view");

    let requests = proxy.clone();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(request) = serde_json::from_str(&line) {
                let _ = requests.send_event(Msg::Request(request));
            }
        }
        std::process::exit(0);
    });

    let (mut queue, mut current, mut ready): (VecDeque<Value>, Option<Pending>, bool) = Default::default();
    let mut out = std::io::stdout();
    let mut reply = move |id: u64, status: u64, body: &str| {
        let line = json!({ "id": id, "status": status, "body": body });
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    };
    let token_js = serde_json::to_string(&token).unwrap();
    let call = move |p: &Pending| {
        let script = format!(
            "(async()=>{{let status=0,body='';try{{\
             const h={{Authorization:'OAuth '+{token_js}}};const b={body};\
             if(b!==null)h['Content-Type']='application/json';\
             const r=await fetch({url},{{method:{method},headers:h,body:b}});\
             status=r.status;body=(await r.text()).slice(0,200000)}}catch(e){{body=String(e)}}\
             window.ipc.postMessage(JSON.stringify({{id:{id},status,body}}))}})()",
            url = serde_json::to_string(&p.url).unwrap(),
            method = serde_json::to_string(&p.method).unwrap(),
            body = serde_json::to_string(&p.body).unwrap(),
            id = p.id,
        );
        script
    };

    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(Msg::Loaded) => ready = true,
            Event::UserEvent(Msg::Request(r)) => {
                // The token goes along with every request, so it must not leave SoundCloud.
                let url = r["url"].as_str().unwrap_or_default();
                if url.starts_with("https://api-v2.soundcloud.com/") || url == GRAPH {
                    queue.push_back(r);
                } else {
                    reply(r["id"].as_u64().unwrap_or_default(), 0, "refused: not the SoundCloud API");
                }
            }
            Event::UserEvent(Msg::Answer(a)) => {
                let (Some(id), Some(status)) = (a["id"].as_u64(), a["status"].as_u64()) else { return };
                let body = a["body"].as_str().unwrap_or_default();
                let Some(p) = current.as_mut().filter(|p| p.id == id) else { return };
                if status == 403 && body.contains("captcha-delivery") && p.tries < CHALLENGE_TRIES {
                    // A person has to slide a puzzle on the page itself.
                    if !p.challenged {
                        p.challenged = true;
                        window.set_visible(true);
                        window.set_focus();
                    }
                    p.tries += 1;
                    let proxy = proxy.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_secs(2));
                        let _ = proxy.send_event(Msg::Retry(id));
                    });
                } else {
                    if p.challenged {
                        window.set_visible(false);
                    }
                    reply(id, status, body);
                    current = None;
                }
            }
            Event::UserEvent(Msg::Retry(id)) => {
                if let Some(p) = current.as_ref().filter(|p| p.id == id) {
                    let _ = view.evaluate_script(&call(p));
                }
            }
            // The window only hides; a request waiting for the puzzle gives up.
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                window.set_visible(false);
                if let Some(p) = current.take() {
                    reply(p.id, 403, "the verification was closed");
                }
            }
            _ => {}
        }
        if ready && current.is_none() {
            if let Some(r) = queue.pop_front() {
                let p = Pending {
                    id: r["id"].as_u64().unwrap_or_default(),
                    method: r["method"].as_str().unwrap_or("GET").to_owned(),
                    url: r["url"].as_str().unwrap_or_default().to_owned(),
                    body: r["body"].as_str().map(str::to_owned),
                    tries: 0,
                    challenged: false,
                };
                let _ = view.evaluate_script(&call(&p));
                current = Some(p);
            }
        }
    });
}
