//! What only Windows shows. In a file of its own, since the Prove check judges a changed test file by the tests in it
//! that its Linux runner compiles.
use super::location::describe;
use crate::store::Store;

#[test]
fn a_linked_workflows_path_is_shown_with_backslashes_only() {
    let db = Store::open(":memory:".as_ref()).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let root = r"C:\Users\dev\project";
    let shown = db
        .with_immediate(|tx| {
            tx.execute("INSERT INTO workflow_projects(workflow_id,root) VALUES(?1,?2)", [id.as_str(), root])?;
            describe(tx, &id)
        })
        .unwrap();
    assert_eq!(shown["file"], format!(r"{root}\.codync\workflows\{id}.js"));
}
