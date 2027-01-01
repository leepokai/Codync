use codync_workflow::{graph::BotState, model::default_graph, script};

#[test]
fn canvas_script_round_trip_preserves_the_bot_and_task_without_a_host() {
    let source = r#"export const meta = { name: "Review", description: "" }
const answer = await agent("Review the patch", { bot: "reviewer", required: true })
return answer"#;
    let applied = script::prepare(|_| false, source, &default_graph(), "", &|_| BotState::Ok).unwrap();
    assert_eq!(applied.source, "graph");
    let generated = script::generate("Review", &applied.graph);
    let restored = script::prepare(|_| false, &generated, &applied.graph, source, &|_| BotState::Ok).unwrap();
    assert_eq!(restored.graph, applied.graph);
    assert_eq!(script::agent_ids(|_| false, &generated).unwrap(), ["reviewer"]);
}

#[test]
fn only_declared_harnesses_are_accepted_and_spreads_cannot_choose_one() {
    let source = r#"export const meta = { name: "Review", description: "" }
return await agent("Review", { harness: { id: "one" } })"#;
    assert_eq!(script::requests(|_| false, source).unwrap_err().to_string(), "unknown workflow harness");
    assert_eq!(script::requests(|id| id == "one", source).unwrap().len(), 1);
    let indirect = source.replace("harness: { id: \"one\" }", "...(args.input ? { harness: { id: 'one' } } : {})");
    assert_eq!(script::requests(|_| true, &indirect).unwrap_err().to_string(), "declare workflow permissions directly");
}
