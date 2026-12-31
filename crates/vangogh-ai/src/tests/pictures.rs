use super::*;
use crate::agent::ProjectAssets;
use futures::future::BoxFuture;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Keeps the pictures it is given, and needs a moment for each.
#[derive(Debug, Default)]
struct Saved(Mutex<Vec<PathBuf>>);

impl ProjectAssets for Saved {
    fn lookup(&self, _: String) -> BoxFuture<'_, Result<String, String>> {
        unreachable!()
    }
    fn verify(&self, _: Vec<crate::research::AssetReference>) -> BoxFuture<'_, Result<(), String>> {
        unreachable!()
    }
    fn save_reference(&self, _: crate::research::TextReference) -> BoxFuture<'_, Result<String, String>> {
        unreachable!()
    }
    fn save_picture(&self, file: PathBuf) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            tokio::task::yield_now().await;
            self.0.lock().unwrap().push(file);
            Ok(())
        })
    }
    fn record_source(&self, _: crate::research::AssetSource) -> BoxFuture<'_, Result<String, String>> {
        unreachable!()
    }
}

/// A run that only does what its skill lists can't look for a picture: it isn't told about them, and
/// adds none to the project.
#[tokio::test]
async fn a_finished_picture_is_saved_only_where_the_agent_can_use_it() {
    let naming = crate::skills::builtin_skills().into_iter().map(|(s, _)| s).find(|s| s.name == "rename-layers");
    assert!(naming.as_ref().unwrap().tools.is_some());
    for (skill, kept) in [(None, vec![PathBuf::from("made.png")]), (naming, vec![])] {
        let (live, reg, tools) = setup();
        let mut script = FakeProvider::new(vec![end_turn("unused")]);
        script.makes_picture = Some("made.png".into());
        let provider = Provider::new(script);
        let saved = Arc::new(Saved::default());
        let mut cfg = RunConfig::new("m");
        (cfg.pictures, cfg.skill) = (true, skill);
        cfg.assets = Some(saved.clone());
        Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut Draft::new(&live), &mut IdGen::for_session(50, &live), "A hero", &cfg, &mut |_| {})
            .await;
        assert_eq!(*saved.0.lock().unwrap(), kept);
        let told = crate::agent::system_prompt(&cfg).contains("saves each picture you generate");
        assert_eq!(told, !kept.is_empty());
    }
}
