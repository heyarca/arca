//! Which model each kind of work runs on. This is the only table: tasks and split parts are routed
//! here, and the window reads the answer to name the model on a split card.
use super::super::picker;
use super::Kind;
use serde_json::{Value, json};

/// Routine coding on Sol, hard work on Opus, UI on Sonnet, then the next family a signed-in
/// subscription offers.
const WANT: [(Kind, [(&str, &str); 3]); 3] = [
    (
        Kind::Routine,
        [
            ("codex", "sol"),
            ("codex", "gpt"),
            ("claudeAgent", "sonnet"),
        ],
    ),
    (
        Kind::Hard,
        [
            ("claudeAgent", "opus"),
            ("codex", "astra"),
            ("codex", "gpt"),
        ],
    ),
    (
        Kind::Ui,
        [
            ("claudeAgent", "sonnet"),
            ("claudeAgent", "opus"),
            ("codex", "gpt"),
        ],
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub(in crate::desktop_chat) struct Pick {
    pub provider: String,
    pub model: String,
}

/// The first wanted family a signed-in subscription has, else that subscription's default model.
/// A usage-billed model is never picked here.
pub(in crate::desktop_chat) fn pick(catalog: &Value, kind: Kind) -> Option<Pick> {
    let ready: Vec<(&Value, Vec<&Value>)> = catalog["providers"]
        .as_array()?
        .iter()
        .filter(|p| picker::can_run(p) && p["subscription"] == true)
        .map(|p| {
            let models = p["models"].as_array().into_iter().flatten();
            (p, models.filter(|m| !picker::metered_model(m)).collect())
        })
        .filter(|(_, models): &(_, Vec<_>)| !models.is_empty())
        .collect();
    let named = |m: &Value, family: &str| {
        ["slug", "name"].iter().any(|key| {
            m[*key]
                .as_str()
                .is_some_and(|v| v.to_lowercase().contains(family))
        })
    };
    let (_, wanted) = WANT.iter().find(|(k, _)| *k == kind)?;
    let found = wanted.iter().find_map(|(driver, family)| {
        ready
            .iter()
            .filter(|(p, _)| p["driver"] == *driver)
            .find_map(|(p, models)| Some((*p, *models.iter().find(|m| named(m, family))?)))
    });
    let (provider, model) = found.or_else(|| {
        let (p, models) = ready.first()?;
        let default = models.iter().find(|m| m["isDefault"] == true);
        Some((*p, *default.or_else(|| models.first())?))
    })?;
    Some(Pick {
        provider: provider["instanceId"].as_str()?.to_owned(),
        model: model["slug"].as_str()?.to_owned(),
    })
}

/// Where work of this kind runs: `pick`, else the main chat's own model, the one the person chose
/// for the chat that asks. The flag says it is that one, which may bill by use.
pub(in crate::desktop_chat) fn route(
    catalog: &Value,
    kind: Kind,
    own: Option<Pick>,
) -> Option<(Pick, bool)> {
    let runs = |own: &Pick| {
        catalog["providers"].as_array().is_some_and(|rows| {
            rows.iter()
                .any(|p| p["instanceId"] == own.provider.as_str() && picker::can_run(p))
        })
    };
    match pick(catalog, kind) {
        Some(pick) => Some((pick, false)),
        None => own.filter(runs).map(|own| (own, true)),
    }
}

/// The model of every kind, for a card that names it before the person agrees.
pub(in crate::desktop_chat) fn view(catalog: &Value, own: Option<Pick>) -> Value {
    Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            let (pick, _) = route(catalog, kind, own.clone())?;
            Some((
                kind.as_str().to_owned(),
                json!({"provider": pick.provider, "model": pick.model}),
            ))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, driver: &str, subscription: bool, models: &[&str]) -> Value {
        json!({"instanceId":id,"driver":driver,"enabled":true,"installed":true,"status":"ready",
            "auth":{"status":"authenticated"},"subscription":subscription,
            "models":models.iter().map(|m| json!({"slug":m,"name":m})).collect::<Vec<_>>()})
    }
    fn chosen(catalog: &Value, kind: Kind) -> Option<(String, String)> {
        pick(catalog, kind).map(|p| (p.provider, p.model))
    }

    #[test]
    fn each_kind_goes_to_its_family_and_falls_back_to_what_is_signed_in() {
        let both = json!({"providers":[
            provider("codex", "codex", true, &["gpt-6.2-sol", "gpt-6-astra"]),
            provider("claude", "claudeAgent", true, &["claude-opus-5-5", "claude-sonnet-5"]),
        ]});
        let is = |p: &str, m: &str| Some((p.to_owned(), m.to_owned()));
        assert_eq!(chosen(&both, Kind::Routine), is("codex", "gpt-6.2-sol"));
        assert_eq!(chosen(&both, Kind::Hard), is("claude", "claude-opus-5-5"));
        assert_eq!(chosen(&both, Kind::Ui), is("claude", "claude-sonnet-5"));

        // Only ChatGPT is signed in: every kind still has a model.
        let chatgpt = json!({"providers":[provider("codex", "codex", true, &["gpt-6.2-sol", "gpt-6-astra"])]});
        assert_eq!(chosen(&chatgpt, Kind::Hard), is("codex", "gpt-6-astra"));
        assert_eq!(chosen(&chatgpt, Kind::Ui), is("codex", "gpt-6.2-sol"));
        assert_eq!(view(&chatgpt, None)["ui"]["model"], "gpt-6.2-sol");
    }

    #[test]
    fn a_usage_billed_route_is_used_only_as_the_main_chats_own_model() {
        let mut api = provider("codex", "codex", true, &["gpt-6.2-sol"]);
        api["models"][0]["name"] = json!("Sol · API");
        let billed = json!({"providers":[api, provider("claude", "claudeAgent", false, &["claude-opus-5-5"])]});
        let own = |provider: &str| {
            Some(Pick {
                provider: provider.into(),
                model: "claude-opus-5-5".into(),
            })
        };
        for kind in Kind::ALL {
            assert_eq!(chosen(&billed, kind), None, "nothing is picked on its own");
            assert_eq!(route(&billed, kind, None), None);
            let (pick, is_own) = route(&billed, kind, own("claude")).unwrap();
            assert_eq!((pick.provider.as_str(), is_own), ("claude", true));
            assert_eq!(route(&billed, kind, own("signed-out")), None);
        }
        assert_eq!(view(&billed, None), json!({}));
        assert_eq!(view(&billed, own("claude"))["hard"]["provider"], "claude");
        // Once a subscription is signed in, work goes there again.
        let both = json!({"providers":[provider("codex", "codex", true, &["gpt-6.2-sol"]),
            provider("claude", "claudeAgent", false, &["claude-opus-5-5"])]});
        let (pick, is_own) = route(&both, Kind::Hard, own("claude")).unwrap();
        assert_eq!((pick.provider.as_str(), is_own), ("codex", false));
    }
}
