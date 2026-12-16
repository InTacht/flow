//! Generated service worker for a packaged web app.
//!
//! Precaches the shell, checks SHA-384, swaps the cache with
//! `skipWaiting` and `clients.claim`, and rolls back to the previous
//! generation when the page does not report a healthy boot in time.

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use sha2::{Digest as _, Sha384};

/// Default boot guard: five seconds.
pub(crate) const BOOT_GUARD_MS: u32 = 5_000;

/// `sw.js` for `files` (URL, bytes). Integrity is SHA-384.
pub(crate) fn service_worker(files: &[(&str, &[u8])], boot_ms: u32) -> String {
    let mut precache = String::from("[\n");
    let mut sri = String::from("{\n");
    for (url, bytes) in files {
        let url = js_string(url);
        precache.push_str(&format!("  \"{url}\",\n"));
        sri.push_str(&format!("  \"{url}\": \"{}\",\n", integrity(bytes)));
    }
    precache.push(']');
    sri.push('}');
    format!(
        r#"const BOOT_GUARD_MS = {boot_ms};
const CACHE = "flow-shell";
const NEXT = "flow-shell-next";
const PREV = "flow-shell-prev";
const PRECACHE = {precache};
const SRI = {sri};

function bytesToBase64(bytes) {{
  let binary = "";
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]);
  return btoa(binary);
}}

async function sha384(buffer) {{
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-384", buffer));
  return "sha384-" + bytesToBase64(digest);
}}

async function fill(cacheName) {{
  const cache = await caches.open(cacheName);
  await Promise.all(PRECACHE.map(async (url) => {{
    const response = await fetch(url, {{ cache: "no-cache" }});
    if (!response.ok) throw new Error(url);
    const body = await response.clone().arrayBuffer();
    const expected = SRI[url];
    if (expected && (await sha384(body)) !== expected) {{
      throw new Error("sri " + url);
    }}
    await cache.put(url, response);
  }}));
}}

async function copyCache(from, to) {{
  if (!(await caches.has(from))) return;
  const source = await caches.open(from);
  const dest = await caches.open(to);
  for (const request of await source.keys()) {{
    const response = await source.match(request);
    if (response) await dest.put(request, response);
  }}
}}

self.addEventListener("install", (event) => {{
  event.waitUntil(fill(NEXT).then(() => self.skipWaiting()));
}});

self.addEventListener("activate", (event) => {{
  event.waitUntil((async () => {{
    if (await caches.has(CACHE)) {{
      await caches.delete(PREV);
      await copyCache(CACHE, PREV);
    }}
    await caches.delete(CACHE);
    await copyCache(NEXT, CACHE);
    await caches.delete(NEXT);
    await self.clients.claim();
    const timer = setTimeout(async () => {{
      if (await caches.has(PREV)) {{
        await caches.delete(CACHE);
        await copyCache(PREV, CACHE);
        const clients = await self.clients.matchAll({{ type: "window" }});
        for (const client of clients) client.navigate(client.url);
      }}
    }}, BOOT_GUARD_MS);
    self.__flowBootTimer = timer;
  }})());
}});

self.addEventListener("message", (event) => {{
  const type = event.data && event.data.type;
  if (type === "flow-booted") {{
    clearTimeout(self.__flowBootTimer);
    event.waitUntil(caches.delete(PREV));
  }} else if (type === "flow-boot-failed") {{
    clearTimeout(self.__flowBootTimer);
    event.waitUntil((async () => {{
      if (await caches.has(PREV)) {{
        await caches.delete(CACHE);
        await copyCache(PREV, CACHE);
      }}
    }})());
  }}
}});

self.addEventListener("fetch", (event) => {{
  const url = new URL(event.request.url);
  if (!PRECACHE.includes(url.pathname.replace(/^\//, "")) && !PRECACHE.includes(url.pathname) && !PRECACHE.includes(event.request.url)) {{
    return;
  }}
  event.respondWith((async () => {{
    const cache = await caches.open(CACHE);
    const hit = await cache.match(event.request);
    if (hit) return hit;
    return fetch(event.request);
  }})());
}});
"#
    )
}

/// Classic script that registers `sw.js` and reports a healthy boot.
pub(crate) fn register_script(boot_ms: u32) -> String {
    format!(
        r#"if ("serviceWorker" in navigator) {{
  navigator.serviceWorker.register("sw.js");
  const timer = setTimeout(() => {{
    const worker = navigator.serviceWorker.controller;
    if (worker) worker.postMessage({{ type: "flow-boot-failed" }});
  }}, {boot_ms});
  window.addEventListener("load", () => {{
    clearTimeout(timer);
    const worker = navigator.serviceWorker.controller;
    if (worker) worker.postMessage({{ type: "flow-booted" }});
  }});
}}
"#
    )
}

fn integrity(bytes: &[u8]) -> String {
    let digest = Sha384::digest(bytes);
    format!("sha384-{}", B64.encode(digest))
}

fn js_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worker_precaches_with_sri_and_can_roll_back() {
        let files = [
            ("flow.js", &b"console.log(1)"[..]),
            ("app.js", &b"export {}"[..]),
        ];
        let script = service_worker(&files, BOOT_GUARD_MS);
        assert!(script.contains("const BOOT_GUARD_MS = 5000;"), "{script}");
        assert!(script.contains("skipWaiting"), "{script}");
        assert!(script.contains("clients.claim"), "{script}");
        assert!(script.contains("flow-shell-prev"), "{script}");
        assert!(script.contains("sha384-"), "{script}");
        assert!(script.contains("\"flow.js\""), "{script}");
        let expect = integrity(b"console.log(1)");
        assert!(script.contains(&expect), "{script}");
        let register = register_script(BOOT_GUARD_MS);
        assert!(
            register.contains("serviceWorker.register(\"sw.js\")"),
            "{register}"
        );
        assert!(register.contains("flow-booted"), "{register}");
        assert!(register.contains("5000"), "{register}");
    }
}
