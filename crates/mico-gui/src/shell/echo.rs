//! Mico knows the route and sometimes the listener, but cannot see the
//! receiver's audio processing settings or measure its post-processing signal.
use mico_graph::{CALL, Endpoint, Graph, NodeKind};

use crate::app::MicoApp;

pub(super) const ADVICE: &str = "Play the audio in a different app or browser from the call. If you use headphones, you can also turn off echo cancellation in the call app. “Only to Mico” controls local playback.";

impl MicoApp {
    pub(crate) fn echo_warning(&self) -> Option<String> {
        let status = self.status.as_ref()?;
        if !self.running() || self.virtual_mic_unavailable() || status.consumers == 0 {
            return None;
        }
        warning(self.patch.graph()?, &status.mic_listeners)
    }
}

// Browser display names and executable names can differ across audio backends.
fn browser(name: &str) -> Option<&'static str> {
    let name = name.trim().to_ascii_lowercase();
    match name.trim_end_matches(".exe") {
        "brave" | "brave browser" | "brave-browser" => Some("Brave"),
        "chrome" | "google chrome" | "google-chrome" | "google-chrome-stable" => Some("Chrome"),
        "chromium" | "chromium-browser" => Some("Chromium"),
        "msedge" | "microsoft edge" | "microsoft-edge" => Some("Edge"),
        "firefox" | "mozilla firefox" | "firefox-esr" => Some("Firefox"),
        "safari" => Some("Safari"),
        _ => None,
    }
}

fn warning(graph: &Graph, listeners: &[String]) -> Option<String> {
    let known = listeners.iter().filter(|name| {
        !name.trim().is_empty() && !name.eq_ignore_ascii_case("Unknown application")
    });
    let anonymous = known.clone().next().is_none();
    for node in &graph.nodes {
        let NodeKind::Application { application, .. } = &node.kind else {
            continue;
        };
        let name = application.name.trim();
        let family = browser(name);
        let same = known.clone().any(|listener| {
            name.eq_ignore_ascii_case(listener.trim())
                || family.is_some() && family == browser(listener)
        });
        if (same || anonymous && family.is_some())
            && graph.audible(&Endpoint::new(&node.id, "out"), CALL)
        {
            return Some(if same {
                format!("{name} may cancel its own audio as echo")
            } else {
                format!("Echo cancellation may hide {name} audio in calls")
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mico_graph::{Application, HEADPHONES, Link, Node, default_graph};

    #[test]
    fn warns_only_for_a_possible_return_path() {
        let mut g = default_graph();
        let listeners = ["brave.exe".into()];
        g.nodes.push(Node::new(
            "tab",
            NodeKind::Application {
                application: Application {
                    id: "app:Brave".into(),
                    name: "Brave Browser".into(),
                    title: None,
                },
                exclusive: true,
            },
        ));
        g.links
            .push(Link::new("preview", ("tab", "out"), (HEADPHONES, "in")));
        assert!(warning(&g, &listeners).is_none());
        g.links
            .push(Link::new("send", ("tab", "out"), (CALL, "in")));
        assert!(warning(&g, &listeners).unwrap().contains("its own audio"));
        assert!(warning(&g, &[]).unwrap().contains("may hide"));
        assert!(warning(&g, &["Firefox".into()]).is_none());
        g.node_mut("tab").unwrap().enabled = false;
        assert!(warning(&g, &listeners).is_none());
        g.node_mut("tab").unwrap().enabled = true;
        g.node_mut("tab").unwrap().set_gain_db(f32::NEG_INFINITY);
        assert!(warning(&g, &listeners).is_none());
    }
}
