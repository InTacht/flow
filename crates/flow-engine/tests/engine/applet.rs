//! `<AppletHost>`: a sandboxed local view, live theme tokens, and a typed bridge.

use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use flow_base::Theme;
use flow_engine::Environment;
use flow_kernel::{MountBatch, MountItem};

use super::components::start_with;

fn texts(batch: &MountBatch) -> Vec<String> {
    batch
        .items
        .iter()
        .filter_map(|item| match item {
            MountItem::Text { text, .. } => Some(text.text.clone()),
            _ => None,
        })
        .collect()
}

fn wait_until(rx: &Receiver<MountBatch>, mut pred: impl FnMut(&[String]) -> bool) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut last = Vec::new();
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left.min(Duration::from_millis(400))) {
            Ok(batch) => {
                last = texts(&batch);
                if pred(&last) {
                    return last;
                }
            }
            Err(_) => {
                if pred(&last) {
                    return last;
                }
            }
        }
    }
    last
}

#[test]
fn applet_is_sandboxed_inherits_theme_and_round_trips_messages() {
    let dir = std::env::temp_dir().join(format!(
        "flow-applet-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let applet = dir.join("applet.tsx");
    std::fs::write(
        &applet,
        r#"
import { Clipboard, Text, effect, host, mount, signal, token } from "@intacht/flow";

const line = signal("boot");
let note = "pending";
try {
  host.post("admin", { escalate: true });
  note = "admin posted";
} catch (error) {
  note = String(error);
}
host.on("message", (data) => {
  host.post("message", { echo: data });
  line.set(note + "|" + JSON.stringify(data));
});
effect(() => {
  const color = token("primary");
  Clipboard.readText().then(
    () => {
      note = "granted";
      line.set(color + "|granted|");
    },
    (error) => {
      note = String(error);
      line.set(color + "|" + note + "|");
    },
  );
});
mount(() => <Text>{token("primary") + "|" + line()}</Text>);
"#,
    )
    .unwrap();
    let src = serde_json::to_string(&applet).unwrap();
    let app = format!(
        r##"
import {{ AppletHost, Text, View, mount, setTheme, signal }} from "@intacht/flow";

setTheme({{ cssVars: {{ light: {{ primary: "#010101" }}, dark: {{ primary: "#010101" }} }} }});
const reply = signal("");
mount(() => (
  <View>
    <AppletHost
      src={src}
      capabilities={{{{ clipboard: true, host: ["message"] }}}}
      onMessage={{(message) => reply.set(JSON.stringify(message))}}
      bridge={{(bridge) => bridge.postMessage({{ ping: 1 }})}}
    />
    <Text>{{reply}}</Text>
  </View>
));
"##
    );
    let (engine, rx) = start_with(
        &app,
        Environment::default(),
        Some(r#"{"host":["message"]}"#),
        None,
    );
    let first = wait_until(&rx, |lines| {
        let joined = lines.join("\n");
        joined.contains("#010101ff") && joined.contains("not granted") && joined.contains("ping")
    });
    let joined = first.join("\n");
    assert!(
        joined.contains("#010101ff"),
        "theme token missing: {joined}"
    );
    assert!(
        joined.contains("not granted"),
        "clipboard grant leaked or was not denied: {joined}"
    );
    assert!(joined.contains("ping"), "bridge reply missing: {joined}");

    engine.control().set_tokens(Some(
        Theme::from_json(
            r##"{ "cssVars": { "light": { "primary": "#112233" }, "dark": { "primary": "#112233" } } }"##,
        )
        .unwrap()
        .into_tokens(),
    ));
    let next = wait_until(&rx, |lines| lines.join("\n").contains("#112233ff"));
    assert!(
        next.join("\n").contains("#112233ff"),
        "live theme did not reach the applet: {}",
        next.join("\n")
    );
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}
