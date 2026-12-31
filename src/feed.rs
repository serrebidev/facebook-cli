use crate::browser::{Browser, Tab};
use crate::cdp::Res;
use crate::daemon::{Daemon, Out};
use crate::messenger::one_line;
use crate::ops::Args;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Notify, oneshot};

#[derive(Clone, Debug, Default)]
pub struct Post {
    pub author: String,
    /// The author's profile path (/vanity or /profile.php?id=), when the card
    /// linked one. Group posts merge the group name into `author`, so the
    /// name alone cannot resolve the person; this path can.
    pub author_ref: String,
    pub time: String,
    pub stats: String,
    pub text: String,
    pub url: String,
    pub ad: bool,
    pub reaction_label: String,
    pub reaction_pressed: Option<bool>,
}

fn format_post(d: &Daemon, p: &Post, urls: bool, reaction_state: bool) -> String {
    let text = one_line(&p.text);
    let id = if p.url.is_empty() {
        "-".to_string()
    } else if urls {
        p.url.clone()
    } else {
        d.refs.put('p', &p.url)
    };
    let ad = if p.ad { " [ad]" } else { "" };
    format!(
        "{}{}{id}\t{}{ad}\t{}\t{}\t{text}",
        if reaction_state { reaction_prefix(p) } else { String::new() },
        author_ref_prefix(&p.author_ref),
        one_line(&p.author),
        one_line(&p.time),
        p.stats
    )
}

fn reaction_prefix(p: &Post) -> String {
    if p.reaction_label.is_empty() { return String::new(); }
    let pressed = p.reaction_pressed.map(|value| value.to_string()).unwrap_or_default();
    format!("ru\t{}\t{pressed}\n", one_line(&p.reaction_label))
}

/// The line that carries a post's author profile path, printed before the
/// post line itself (the same prefix-line shape as a comment's `cu` line).
fn author_ref_prefix(author_ref: &str) -> String {
    if author_ref.is_empty() {
        String::new()
    } else {
        format!("au\t{}\n", one_line(author_ref))
    }
}

/// A wedged Chrome call must end the pump (so the next `fb feed` can start a new one), not hang it.
async fn bounded<T>(secs: u64, f: impl std::future::Future<Output = Res<T>>) -> Res<T> {
    tokio::time::timeout(Duration::from_secs(secs), f)
        .await
        .map_err(|_| "feed page stopped responding".to_string())?
}

async fn wait_main(b: &Browser, t: &Tab) -> Res<()> {
    let t0 = Instant::now();
    while b.eval(t, "!!document.querySelector('[role=main]')").await? != Value::Bool(true) {
        if t0.elapsed() > Duration::from_secs(15) {
            return Err("page did not load (logged out? run `fb login`)".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// Posts that newly appeared on screen. Most arrive with the permalink focus revealed; the rest
/// resolve via a trusted hover (the page script ends a batch with at most one of those, so its
/// hover coordinates stay valid).
async fn step(b: &Browser, t: &Tab) -> Res<Vec<Post>> {
    let mut out = Vec::new();
    loop {
        let raw = b.eval(t, "window.__fbFeed.step()").await?;
        let batch = raw.as_array().cloned().unwrap_or_default();
        if batch.is_empty() {
            return Ok(out);
        }
        for p in batch {
            if let Some(post) = resolve(b, t, &p).await? {
                // A post with no permalink (sponsored and suggested cards
                // usually have none) can never be opened, reacted to or
                // commented on — every action keys off the ref — so it
                // does not belong in the listing (BlindFB #21).
                if !post.url.is_empty() {
                    out.push(post);
                }
            } else {
                return Ok(out);
            }
        }
    }
}

/// `None` when the hovered card changed under the pointer; the page script retries it next step.
async fn resolve(b: &Browser, t: &Tab, p: &Value) -> Res<Option<Post>> {
    let mut url = p["url"].as_str().unwrap_or("").to_string();
    if let Some(h) = p["hover"].as_array()
        && let (Some(x), Some(y)) = (h[0].as_f64(), h[1].as_f64())
    {
        b.hover(t, x, y).await?;
        tokio::time::sleep(Duration::from_millis(30)).await;
        let r = b
            .eval(t, &format!("window.__fbFeed.href({x},{y},{})", p["pos"]))
            .await?;
        if r.is_null() {
            return Ok(None);
        }
        url = r.as_str().unwrap_or("").to_string();
    }
    if !crate::ops::is_post_path(&url) {
        url = p["alt"].as_str().unwrap_or("").to_string();
    }
    if !crate::ops::is_post_path(&url) {
        url.clear();
    }
    let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
    Ok(Some(Post {
        author: s("author"),
        reaction_label: s("reaction_label"),
        reaction_pressed: p["reaction_pressed"].as_bool(),
        author_ref: s("aref"),
        time: s("time"),
        stats: format!(
            "{}/{}/{}",
            p["r"].as_str().unwrap_or("0"),
            p["c"].as_str().unwrap_or("0"),
            p["s"].as_str().unwrap_or("0")
        ),
        text: s("text"),
        url,
        ad: p["ad"] == Value::Bool(true),
    }))
}

/// Scroll a profile, page or group; keep all rows from each step for a later cumulative request.
async fn collect(
    d: &Daemon,
    b: &Browser,
    t: &Tab,
    url: &str,
    args: &Args,
    out: &Out,
    kind: &str,
) -> Res<()> {
    let (n, urls) = (args.n.unwrap_or(10), args.flag("urls"));
    let cached = if args.flag("continue") && t.kind == kind {
        serde_json::from_value::<(Vec<String>, std::collections::HashSet<String>)>(
            b.eval(t, "window.__fbPosts").await?,
        )
        .ok()
    } else {
        None
    };
    let (mut lines, mut seen_urls) = match cached {
        Some(snapshot) => snapshot,
        None => {
            b.goto(t, url).await?;
            Default::default()
        }
    };
    wait_main(b, t).await?;
    let t0 = Instant::now();
    for line in lines.iter().take(n) {
        out.line(line);
    }
    let mut last = Instant::now();
    // End of the rendered list: window pinned to the bottom with a stable
    // height while steps come back empty. A short profile or group used to
    // pay the full 12 s no-post stall; a page still growing (lazy load in
    // flight changes the height) or not yet at its bottom keeps the stall.
    let mut end_h: Option<i64> = None;
    let mut end_since: Option<Instant> = None;
    while lines.len() < n
        && last.elapsed() < Duration::from_secs(12)
        && t0.elapsed() < Duration::from_secs(90)
    {
        let posts = step(b, t).await?;
        if !posts.is_empty() {
            last = Instant::now();
            end_h = None;
            end_since = None;
        } else if let Ok(end) = b.eval(t, "window.__fbFeed.atEnd()").await {
            let h = end["h"].as_i64().unwrap_or(-1);
            // Settled time only counts while nothing is loading: while a
            // fetch is in flight the height has not moved YET, and counting
            // it truncated pages whose next posts were seconds out (a slow
            // pagination response reads exactly like the end of the page).
            let loading = end["loading"] == Value::Bool(true);
            if !loading && end["bottom"] == Value::Bool(true) && end_h == Some(h) {
                if end_since.is_some_and(|s| s.elapsed() > Duration::from_millis(2500)) {
                    break;
                }
            } else {
                end_h = Some(h);
                end_since = Some(Instant::now());
            }
        }
        for p in posts {
            if seen_urls.insert(p.url.clone()) {
                let line = format_post(d, &p, urls, args.flag("reaction-state"));
                if lines.len() < n {
                    out.line(&line);
                }
                lines.push(line);
            }
        }
        b.eval(t, "window.__fbFeed.scroll()").await?;
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    b.eval(
        t,
        &format!(
            "window.__fbPosts={};true",
            serde_json::to_string(&(lines, seen_urls)).map_err(|e| e.to_string())?
        ),
    )
    .await?;
    Ok(())
}

async fn collect_url(d: &Daemon, b: &Arc<Browser>, url: &str, args: &Args, out: &Out) -> Res<()> {
    let kind = format!("posts:{url}:{}:{}:{}", args.flag("full"), args.flag("urls"), args.flag("reaction-state"));
    let t = b.acquire_kind(&kind).await?;
    let r = collect(d, b, &t, url, args, out, &kind).await;
    b.release_as(t, if r.is_ok() { &kind } else { "" }).await;
    r
}

/// Search results that hold posts or videos. Facebook shows those as feed cards (2026-12-30),
/// so the feed's own reader takes them; people, pages, groups and events between them come
/// from `F.searchNow`. Rows as in `F.search`: name, target, details, kind, web address.
pub async fn search_cards(
    d: &Daemon,
    b: &Arc<Browser>,
    out: &Out,
    url: &str,
    n: usize,
) -> Res<()> {
    let t = b.acquire().await?;
    let r = async {
        b.goto(&t, url).await?;
        wait_main(b, &t).await?;
        let (t0, mut last) = (Instant::now(), Instant::now());
        let mut seen = std::collections::HashSet::new();
        let mut settled: Option<(i64, Instant)> = None;
        while seen.len() < n
            && last.elapsed() < Duration::from_secs(12)
            && t0.elapsed() < Duration::from_secs(25)
        {
            let found = b.eval(&t, "window.__fb.searchNow()").await?;
            let mut rows = found.as_array().cloned().unwrap_or_default();
            let posts = step(b, &t).await?;
            rows.extend(posts.iter().filter(|p| !p.ad).map(search_row));
            let before = seen.len();
            for row in rows {
                if seen.len() < n && seen.insert(row[4].as_str().unwrap_or("").to_string()) {
                    let cells: Vec<String> = row
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| crate::ops::cell(d, c))
                        .collect();
                    out.line(cells.join("\t"));
                }
            }
            if seen.len() > before {
                last = Instant::now();
                settled = None;
            } else {
                if seen.is_empty() && b.eval(&t, "window.__fb.noResults()").await? == Value::Bool(true)
                {
                    break;
                }
                let end = b.eval(&t, "window.__fbFeed.atEnd()").await?;
                let h = end["h"].as_i64().unwrap_or(-1);
                let resting = end["loading"] != Value::Bool(true) && end["bottom"] == Value::Bool(true);
                let still = settled.filter(|(at, _)| resting && *at == h);
                if !seen.is_empty()
                    && still.is_some_and(|(_, since)| since.elapsed() > Duration::from_millis(2500))
                {
                    break;
                }
                settled = still.or_else(|| resting.then(|| (h, Instant::now())));
            }
            b.eval(&t, "window.__fbFeed.scroll()").await?;
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        if seen.is_empty() {
            out.err("no results\n");
        }
        Ok(())
    }
    .await;
    b.release(t).await;
    r
}

fn search_row(p: &Post) -> Value {
    let web = format!("https://www.facebook.com{}", p.url);
    let video = ["/reel/", "/videos/", "/watch"].iter().any(|part| p.url.contains(part));
    let text = one_line(&p.text);
    let mut details: String = text.chars().take(160).collect();
    if details.len() < text.len() {
        details.push('…');
    }
    if video {
        json!([p.author, web, details, "video", web])
    } else {
        json!([p.author, {"r": "u", "v": p.url}, details, "post", web])
    }
}

pub async fn posts(d: &Daemon, args: &[String], out: &Out) -> Res<()> {
    let a = crate::ops::parse(args, &[], &["full", "urls", "reaction-state", "continue"])?;
    let b = d.browser(out).await?;
    let who = a.pos.first().map(String::as_str).unwrap_or("me");
    let p = crate::ops::profile_path(d, &b, who).await?;
    collect_url(d, &b, &format!("https://www.facebook.com{p}"), &a, out).await
}

/// The saved items on facebook.com/saved, with the same row shape as
/// `posts` (ref, author, time, counts, text), so everything that works on
/// a post works on these rows. The saved page renders no feed story
/// cards, so the old `collect` over it silently returned empty even when
/// saved items existed; `savedItems()` in feed.js reads its item cards.
pub async fn saved(d: &Daemon, args: &[String], out: &Out) -> Res<()> {
    let a = crate::ops::parse(args, &[], &["full", "urls", "reaction-state"])?;
    let b = d.browser(out).await?;
    let kind = format!("saved:{}:{}", a.flag("urls"), a.flag("full"));
    let t = b.acquire_kind(&kind).await?;
    let r = collect_saved(d, &b, &t, &a, out).await;
    b.release_as(t, if r.is_ok() { &kind } else { "" }).await;
    r
}

/// Take a post out of your saved items. Only its card on facebook.com/saved
/// can: the card's More menu holds Unsave, while the post's own menu keeps
/// offering "Save post" for a post that is already saved.
pub async fn unsave(d: &Daemon, args: &[String], out: &Out) -> Res<()> {
    let a = crate::ops::parse(args, &[], &[])?;
    let spec = a.pos.first().ok_or("usage: unsave <post>")?;
    let url = crate::ops::resolve_post_strict(d, spec).await?;
    let b = d.browser(out).await?;
    let gen0 = b.generation.load(std::sync::atomic::Ordering::SeqCst);
    let _account = d.account.read().await;
    if b.generation.load(std::sync::atomic::Ordering::SeqCst) != gen0 {
        return Err(
            "the account changed while this command waited; nothing was done, try again".into(),
        );
    }
    let t = b.acquire().await?;
    let r = unsave_on_page(&b, &t, &url).await;
    // the saved page changed under this tab: never hand it out again as is
    b.release(t).await;
    r?;
    out.line(format!("unsaved\t{url}"));
    Ok(())
}

async fn unsave_on_page(b: &Browser, t: &Tab, url: &str) -> Res<()> {
    b.goto(t, "https://www.facebook.com/saved").await?;
    wait_main(b, t).await?;
    let call = format!("window.__fbFeed.unsave({})", Value::from(url));
    let t0 = Instant::now();
    loop {
        let r = b.eval(t, &call).await?;
        if let Some(e) = r["err"].as_str() {
            return Err(e.to_string());
        }
        if !r["ok"].is_null() {
            return Ok(());
        }
        if t0.elapsed() > Duration::from_secs(20) {
            return Err("that post is not in your saved items".into());
        }
        b.eval(t, "window.__fbFeed.scroll()").await?;
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

async fn collect_saved(d: &Daemon, b: &Browser, t: &Tab, args: &Args, out: &Out) -> Res<()> {
    let n = args.n.unwrap_or(10);
    let urls = args.flag("urls");
    b.goto(t, "https://www.facebook.com/saved").await?;
    wait_main(b, t).await?;
    let t0 = Instant::now();
    let mut seen = std::collections::HashSet::new();
    let mut emitted = 0usize;
    let mut last = Instant::now();
    let mut end_h: Option<i64> = None;
    let mut end_since: Option<Instant> = None;
    while emitted < n && last.elapsed() < Duration::from_secs(12) && t0.elapsed() < Duration::from_secs(90) {
        let raw = b.eval(t, "window.__fbFeed.savedItems()").await?;
        let mut fresh = 0usize;
        for item in raw.as_array().cloned().unwrap_or_default() {
            if emitted >= n {
                break;
            }
            let url = item["url"].as_str().unwrap_or("").to_string();
            if url.is_empty() || !seen.insert(url.clone()) {
                continue;
            }
            fresh += 1;
            emitted += 1;
            let kind = item["kind"].as_str().unwrap_or("");
            let text = item["text"].as_str().unwrap_or("");
            let text = if kind.is_empty() || kind == "Post" || text.starts_with(kind) {
                text.to_string()
            } else {
                format!("{kind}: {text}")
            };
            out.line(format_post(d, &Post {
                author: item["author"].as_str().unwrap_or("").to_string(),
                stats: "0/0/0".to_string(),
                text,
                url,
                ..Default::default()
            }, urls, false));
        }
        if fresh > 0 {
            last = Instant::now();
            end_h = None;
            end_since = None;
        } else if let Ok(end) = b.eval(t, "window.__fbFeed.atEnd()").await {
            let h = end["h"].as_i64().unwrap_or(-1);
            let loading = end["loading"] == Value::Bool(true);
            if !loading && end["bottom"] == Value::Bool(true) && end_h == Some(h) {
                if end_since.is_some_and(|s| s.elapsed() > Duration::from_millis(2500)) {
                    break;
                }
            } else {
                end_h = Some(h);
                end_since = Some(Instant::now());
            }
        }
        b.eval(t, "window.__fbFeed.scroll()").await?;
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Ok(())
}

/// Home feed read-ahead: a background tab keeps scrolling so `fb feed` can answer from memory.
#[derive(Default)]
pub struct FeedBuf {
    inner: Mutex<Inner>,
    wake: Notify,
}

#[derive(Default)]
struct Inner {
    posts: Vec<Post>,
    cursor: usize,
    running: bool,
    /// the browser handle of the latest `fb feed` call (a crashed one is replaced on reconnect)
    browser: Option<Arc<Browser>>,
    /// a refresh arrived while a pump was running; the pump respawns itself on exit
    restart: bool,
    /// how many unread posts the current `fb feed` call is waiting for
    want: usize,
    epoch: u64,
    started: Option<Instant>,
    error: Option<String>,
    /// page scripts `fb post-menu` runs in this tab, where the listed posts' cards live
    actions: Vec<(String, oneshot::Sender<Res<Value>>)>,
}

/// Idle time before the pump nudges the page for more posts, by how many
/// nudges have already gone unanswered since the last new post: the first
/// nudge comes quickly (a stalled page usually resumes within a second of
/// one), later ones back off so a genuinely exhausted feed is not hammered.
/// (BlindFB #106: at a flat 3 s, the wait for the first nudge left silent
/// gaps of about 4 s in the feed.)
fn nudge_delay(unanswered: u32) -> Duration {
    Duration::from_secs(1).saturating_mul(1 << unanswered.min(3))
}

/// Read-ahead beyond what callers asked for. Small on purpose: Facebook keeps only the last
/// 10-25 posts of a scrolled feed mounted, and post-menu needs the cards of the posts being
/// read still there.
const AHEAD: usize = 5;
const STALE: Duration = Duration::from_secs(20 * 60);

impl FeedBuf {
    async fn pump(self: Arc<Self>, mut epoch: u64) {
        loop {
            let Some(b) = self.inner.lock().await.browser.clone() else {
                break;
            };
            let r = self.pump_inner(&b, epoch).await;
            let mut g = self.inner.lock().await;
            if g.restart {
                // `--refresh` arrived while this pump was running: continue as the fresh pump (never two at once)
                g.restart = false;
                g.error = None;
                epoch = g.epoch;
                continue;
            }
            g.running = false;
            // no producer is left to run queued menu actions: answer them now, not at their deadline
            for (_, done) in g.actions.drain(..) {
                let _ = done.send(Err("the feed tab closed before this ran; nothing was pressed".into()));
            }
            if g.epoch == epoch
                && let Err(e) = r
            {
                g.error = Some(e);
            }
            break;
        }
        self.wake.notify_waiters();
    }

    async fn pump_inner(&self, b: &Arc<Browser>, epoch: u64) -> Res<()> {
        if self.inner.lock().await.epoch != epoch {
            return Ok(());
        }
        let t = bounded(60, b.new_tab(None)).await?;
        let open = || {
            bounded(60, async {
                b.goto(&t, "https://www.facebook.com/").await?;
                wait_main(b, &t).await
            })
        };
        let r = async {
            open().await?;
            let mut last = Instant::now();
            let mut reloads = 0;
            let mut nudged = Instant::now();
            let mut nudges = 0u32;
            let mut seen_urls = std::collections::HashSet::new();
            let mut frozen = false;
            loop {
                let notified = self.wake.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                {
                    let mut g = self.inner.lock().await;
                    if g.epoch != epoch {
                        return Ok(());
                    }
                    // oldest first; one whose caller gave up (timed out) is dropped, never run late
                    g.actions.retain(|(_, done)| !done.is_closed());
                    if !g.actions.is_empty() {
                        let (expr, mut done) = g.actions.remove(0);
                        drop(g);
                        if frozen {
                            b.set_lifecycle(&t, false).await;
                            frozen = false;
                        }
                        // a caller that gives up mid-walk (its timeout) stops the remaining presses
                        let r = tokio::select! {
                            r = bounded(90, b.eval(&t, &expr)) => Some(r),
                            _ = done.closed() => None,
                        };
                        // gave up or hit the 90 s bound: the page script still runs, so stop it there
                        if !matches!(r, Some(Ok(_))) {
                            let _ = bounded(10, b.eval(&t, "window.__fbFeed.stop()")).await;
                        }
                        close_layers(b, &t).await;
                        if let Some(r) = r {
                            let _ = done.send(r);
                        }
                        last = Instant::now();
                        continue;
                    }
                    if g.posts.len() - g.cursor >= AHEAD.max(g.want) {
                        drop(g);
                        // Parked at the read-ahead limit: freeze the page so
                        // the buffered tab costs no CPU while it waits. The
                        // wake below is Rust-side and still fires; stepping
                        // unfreezes first, so a refill is never slowed.
                        if !frozen {
                            b.set_lifecycle(&t, true).await;
                            frozen = true;
                        }
                        let _ = tokio::time::timeout(Duration::from_secs(30), notified).await;
                        last = Instant::now();
                        continue;
                    }
                }
                if frozen {
                    b.set_lifecycle(&t, false).await;
                    frozen = false;
                }
                let posts: Vec<_> = bounded(45, step(b, &t))
                    .await?
                    .into_iter()
                    .filter(|p| p.url.is_empty() || seen_urls.insert(p.url.clone()))
                    .collect();
                if !posts.is_empty() {
                    last = Instant::now();
                    reloads = 0;
                    nudges = 0;
                    let mut g = self.inner.lock().await;
                    if g.epoch != epoch {
                        return Ok(());
                    }
                    g.posts.extend(posts);
                    drop(g);
                    self.wake.notify_waiters();
                } else if last.elapsed() > Duration::from_secs(12) {
                    // Nudging did not help; a fresh load has more posts (seen_urls drops the repeats),
                    // so only quit when reloading stops helping too.
                    if reloads == 2 {
                        return Err("feed stopped loading".into());
                    }
                    reloads += 1;
                    open().await?;
                    last = Instant::now();
                    continue;
                } else if last.elapsed() > nudge_delay(nudges)
                    && nudged.elapsed() > nudge_delay(nudges)
                {
                    // Facebook sometimes stops adding posts at the bottom of the page
                    bounded(10, b.eval(&t, "window.__fbFeed.nudge()")).await?;
                    nudged = Instant::now();
                    nudges += 1;
                }
                bounded(10, b.eval(&t, "window.__fbFeed.scroll()")).await?;
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        .await;
        let _ = tokio::time::timeout(Duration::from_secs(5), b.close(t)).await;
        r
    }

    /// Drop buffered posts (they belong to the previous account); a running pump restarts on the next call.
    pub async fn clear(&self) {
        let mut g = self.inner.lock().await;
        g.epoch += 1;
        g.posts.clear();
        g.cursor = 0;
        g.started = None;
        if g.running {
            g.restart = true; // the running pump hands over to a fresh one for the new epoch
        }
        drop(g);
        self.wake.notify_waiters();
    }

    pub async fn start(self: &Arc<Self>, b: &Arc<Browser>, reset: bool) {
        let mut g = self.inner.lock().await;
        // a replaced browser (Chrome crashed and reconnected) invalidates the running pump too
        let browser_changed = g.browser.as_ref().is_some_and(|old| !Arc::ptr_eq(old, b));
        g.browser = Some(b.clone());
        let stale = g.started.map(|s| s.elapsed() > STALE).unwrap_or(false);
        if reset || stale || browser_changed {
            g.epoch += 1;
            g.posts.clear();
            g.cursor = 0;
            g.error = None;
            g.started = Some(Instant::now());
            if g.running {
                g.restart = true;
                drop(g);
                self.wake.notify_waiters();
                return;
            }
        }
        if !g.running {
            g.running = true;
            g.error = None;
            g.started.get_or_insert_with(Instant::now);
            let epoch = g.epoch;
            tokio::spawn(self.clone().pump(epoch));
        }
    }

    /// Run `expr` in the feed tab between pump steps; `None` when no feed tab is open.
    async fn act(&self, expr: String) -> Option<Res<Value>> {
        let (done, rx) = oneshot::channel();
        {
            let mut g = self.inner.lock().await;
            if !g.running {
                return None;
            }
            g.actions.push((expr, done));
        }
        self.wake.notify_waiters();
        // past the deadline the walk may already have pressed something: report that, never let
        // the caller replay the presses on the post page (dropping rx stops the rest of the walk)
        match tokio::time::timeout(Duration::from_secs(120), rx).await {
            Ok(Ok(r)) => Some(r),
            _ => Some(Err("the feed tab did not finish within 120 s; some presses may have happened, check the post before trying again"
                .into())),
        }
    }

    /// Returns as soon as at least one post is ready instead
    /// of waiting for all `n`: a caller printing rows as they come (the
    /// `fb feed` command) shows the first post at once, not after the last
    /// one loads. `demand` is the caller's total need across repeated calls,
    /// so the pump keeps reading that far ahead.
    async fn take_up_to(&self, n: usize, demand: usize, wait: Duration) -> Res<Vec<Post>> {
        self.take_inner(n, demand, wait, false).await
    }

    async fn take_inner(
        &self,
        n: usize,
        demand: usize,
        wait: Duration,
        wait_for_all: bool,
    ) -> Res<Vec<Post>> {
        let deadline = Instant::now() + wait;
        loop {
            let notified = self.wake.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut g = self.inner.lock().await;
                let have = g.posts.len() - g.cursor;
                if g.want < demand {
                    g.want = demand;
                    self.wake.notify_waiters(); // the producer may be parked at its read-ahead limit
                }
                if have >= n
                    || (have > 0 && !wait_for_all)
                    || (!g.running && have > 0)
                    || Instant::now() > deadline
                {
                    if have == 0 && n > 0 {
                        g.want = 0;
                        return Err("the feed is still loading; try again".into());
                    }
                    let end = (g.cursor + n).min(g.posts.len());
                    let out = g.posts[g.cursor..end].to_vec();
                    g.cursor = end;
                    g.want = 0;
                    if g.cursor >= 100 {
                        // consumed posts are never read again
                        let c = g.cursor;
                        g.posts.drain(..c);
                        g.cursor = 0;
                    }
                    drop(g);
                    self.wake.notify_waiters();
                    return Ok(out);
                }
                if !g.running {
                    return Err(g.error.clone().unwrap_or_else(|| "feed unavailable".into()));
                }
            }
            let _ = tokio::time::timeout(Duration::from_secs(2), notified).await;
        }
    }
}

/// `fb feed`: the next `n` posts. Repeated calls keep scrolling; `--refresh` starts over.
pub async fn feed(d: &Daemon, args: &[String], out: &Out) -> Res<()> {
    let a = crate::ops::parse(args, &[], &["refresh", "full", "urls", "reaction-state"])?;
    let b = d.browser(out).await?;
    d.feed.start(&b, a.flag("refresh")).await;
    let urls = a.flag("urls");
    // Print each post as it is ready (BlindFB #106): the first post is
    // usually readable seconds before the last one loads, and a reader
    // should not have to wait for the whole batch to see it.
    let want = a.n.unwrap_or(10);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut got = 0usize;
    while got < want {
        let wait = deadline.saturating_duration_since(Instant::now());
        match d.feed.take_up_to(want - got, want, wait).await {
            Ok(posts) => {
                if posts.is_empty() {
                    break;
                }
                for p in &posts {
                    out.line(format_post(d, p, urls, a.flag("reaction-state")));
                }
                got += posts.len();
            }
            // Some posts already printed: ending quietly serves the reader
            // better than an error after the fact.
            Err(_) if got > 0 => break,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

const CANCELLED: &str = "cancelled by client; presses after that point were not made";

/// Resolves once the client went away (Ctrl-C, its timeout, a closed connection).
async fn client_gone(out: &Out) {
    while !out.cancelled() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Close whatever menus and dialogs post-menu left open (Escape needs trusted key presses).
async fn close_layers(b: &Browser, t: &Tab) {
    for _ in 0..3 {
        // bounded: a key event Chrome never answers must not wedge the feed pump
        let _ = tokio::time::timeout(Duration::from_secs(5), b.key(t, "Escape", "Escape", 27, 0)).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

/// `fb post-menu <post> [--press <label>]...`: a post's "Actions for this post" menu. Each
/// `--press` presses that label in what the previous press showed (a submenu, a dialog such as
/// Report), and the output describes what shows after the last one. A post `fb feed` listed is
/// worked on its feed card, the only place Facebook offers Interested / Not interested; any
/// other post, or one whose card Facebook has dropped, on the post's own page.
pub async fn post_menu(d: &Daemon, args: &[String], out: &Out) -> Res<()> {
    let a = crate::ops::parse(args, &["press"], &[])?;
    let spec = a.pos.first().ok_or("usage: post-menu <post> [--press <label>]...")?;
    // a post only: on a profile or page the fallback would press the first post's menu there
    let url = crate::ops::resolve_post_strict(d, spec).await?;
    let path = Value::from(a.opts_all("press"));
    let b = d.browser(out).await?;
    let gen0 = b.generation.load(std::sync::atomic::Ordering::SeqCst);
    // a press can change the account (hide, snooze, report): hold it like other mutations
    let _account = d.account.read().await;
    if b.generation.load(std::sync::atomic::Ordering::SeqCst) != gen0 {
        return Err(
            "the account changed while this command waited; nothing was done, try again".into(),
        );
    }
    let card = format!("window.__fbFeed.menu({},{path})", Value::from(url.as_str()));
    let feed = tokio::select! {
        r = d.feed.act(card) => r,
        // dropping the action's receiver makes the feed tab stop the walk before its next press
        _ = client_gone(out) => return Err(CANCELLED.into()),
    };
    let (from, r) = match feed {
        Some(Ok(r)) if r["gone"] != Value::Bool(true) => ("feed", r),
        Some(Err(e)) => return Err(e),
        card => {
            // why the feed card was not used, for the caller to explain the shorter menu
            let why = match &card {
                Some(Ok(r)) => r["why"].as_str().unwrap_or("").to_string(),
                _ => "no feed is open".to_string(),
            };
            out.line(format!("feedcard\t{}", one_line(&why)));
            let page = if url.starts_with('/') {
                format!("https://www.facebook.com{url}")
            } else {
                url.clone()
            };
            let t = b.acquire().await?;
            let r = async {
                b.goto(&t, &page).await?;
                wait_main(&b, &t).await?;
                let walk = format!("window.__fbFeed.postMenu({path},{})", Value::from(page.as_str()));
                let r = tokio::select! {
                    r = bounded(90, b.eval(&t, &walk)) => r,
                    _ = client_gone(out) => Err(CANCELLED.into()),
                };
                // a cancelled or timed-out walk is still running in the page: stop it there
                if r.is_err() {
                    let _ = bounded(10, b.eval(&t, "window.__fbFeed.stop()")).await;
                }
                r
            }
            .await;
            close_layers(&b, &t).await;
            b.release(t).await;
            ("post", r?)
        }
    };
    if let Some(e) = r["err"].as_str() {
        return Err(e.to_string());
    }
    out.line(format!("from\t{from}"));
    let s = |v: &Value| one_line(v.as_str().unwrap_or(""));
    if r["done"] == Value::Bool(true) {
        out.line("done");
    } else {
        out.line(format!("title\t{}", s(&r["title"])));
        for line in r["text"].as_array().into_iter().flatten() {
            out.line(format!("text\t{}", s(line)));
        }
        for o in r["options"].as_array().into_iter().flatten() {
            let on = if o[2] == Value::Bool(true) { "on" } else { "" };
            out.line(format!("option\t{}\t{}\t{on}", s(&o[0]), s(&o[1])));
        }
    }
    for note in r["notes"].as_array().into_iter().flatten() {
        out.line(format!("note\t{}", s(note)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Duration, FeedBuf, Instant, author_ref_prefix, nudge_delay, reaction_prefix, Post};

    #[tokio::test]
    async fn a_feed_that_loaded_nothing_in_time_is_an_error() {
        let feed = FeedBuf::default();
        feed.inner.lock().await.running = true;
        let wait = Duration::from_millis(1);
        let e = feed.take_inner(2, 2, wait, true).await.unwrap_err();
        assert!(e.contains("still loading"), "{e}");
        feed.inner.lock().await.posts.push(Post::default());
        assert_eq!(feed.take_inner(2, 2, wait, true).await.unwrap().len(), 1);
    }

    #[test]
    fn first_nudge_is_quick_and_later_nudges_back_off() {
        assert_eq!(nudge_delay(0), Duration::from_secs(1));
        assert_eq!(nudge_delay(1), Duration::from_secs(2));
        assert_eq!(nudge_delay(2), Duration::from_secs(4));
        assert_eq!(nudge_delay(3), Duration::from_secs(8));
        assert_eq!(nudge_delay(9), Duration::from_secs(8));
    }

    #[tokio::test]
    async fn take_up_to_returns_what_is_ready_without_waiting_for_the_rest() {
        let feed = FeedBuf::default();
        {
            let mut g = feed.inner.lock().await;
            g.running = true;
            g.posts.push(Post::default());
            g.posts.push(Post::default());
        }
        let started = Instant::now();
        let out = feed
            .take_up_to(5, 5, Duration::from_secs(30))
            .await
            .unwrap();
        assert_eq!(out.len(), 2);
        assert!(started.elapsed() < Duration::from_secs(5), "took {:?}", started.elapsed());
        // A later call still waits for posts that have not arrived.
        let e = feed
            .take_up_to(3, 3, Duration::from_millis(1))
            .await
            .unwrap_err();
        assert!(e.contains("still loading"), "{e}");
    }

    #[test]
    fn author_ref_prefix_carries_the_profile_path() {
        assert_eq!(
            author_ref_prefix("/profile.php?id=456"),
            "au\t/profile.php?id=456\n"
        );
        assert_eq!(author_ref_prefix("/some.user"), "au\t/some.user\n");
    }

    #[test]
    fn own_reaction_metadata_precedes_its_post() {
        let p = Post { reaction_label: "Remove Love".into(), reaction_pressed: Some(true), ..Post::default() };
        assert_eq!(reaction_prefix(&p), "ru\tRemove Love\ttrue\n");
        assert_eq!(reaction_prefix(&Post::default()), "");
    }

    #[test]
    fn author_ref_prefix_is_empty_without_a_ref() {
        assert_eq!(author_ref_prefix(""), "");
    }
}
