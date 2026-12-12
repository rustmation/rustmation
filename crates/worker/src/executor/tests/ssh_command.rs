use wormation_engine::NodeCatalog;
use wormation_integrations::SshCommands;

use super::*;

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn interrupted_ssh_commands_are_never_replayed(pool: PgPool) {
    let credential = Uuid::new_v4();
    let approvals = json!([{
        "operation": "status",
        "tenantId": DEFAULT_TENANT_ID,
        "credentialId": credential,
        "host": "localhost",
        "port": 22,
        "username": "fixture",
        "fingerprint": "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "command": "/usr/local/bin/service-status",
    }]);
    let mut registry = Registry::with_builtins(&BuiltinOptions::default());
    wormation_integrations::register(
        &mut registry,
        pool.clone(),
        SshCommands::parse(&serde_json::to_vec(&approvals).unwrap()).unwrap(),
    );

    let mut command = node(
        "ssh",
        "integration.sshCommand",
        json!({
            "operation": "status", "credential": credential,
        }),
    );
    command.settings.retry = Some(Retry::default());
    assert!(
        registry
            .check_config(&command)
            .unwrap_err()
            .contains("Retry on failure")
    );
    command.settings.retry = None;
    registry.check_config(&command).unwrap();
    let definition = FlowDefinition {
        nodes: vec![node("start", "trigger.start", Value::Null), command],
        edges: vec![Edge::new("start", "ssh")],
    };

    for parallel_nodes in [false, true] {
        let settings = wormation_db::retention::FlowSettings {
            parallel_nodes,
            ..Default::default()
        };
        let run = start_with_settings(&pool, definition.clone(), json!({}), Some(&settings)).await;
        let claim = run.claim();
        queue::node_started(&pool, claim, "start").await.unwrap();
        queue::node_succeeded(
            &pool,
            claim,
            "start",
            queue::NodeCompletion {
                outputs: &[queue::PortOutput {
                    port: MAIN,
                    items_json: "[{}]",
                    item_count: 1,
                    lineage_json: None,
                }],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        queue::node_started(&pool, claim, "ssh").await.unwrap();
        sqlx::query("UPDATE runs SET heartbeat_at = now() - interval '2 minutes' WHERE tenant_id = $1 AND id = $2")
            .bind(DEFAULT_TENANT_ID).bind(run.id).execute(&pool).await.unwrap();
        assert_eq!(queue::requeue_stale(&pool, 60, 3).await.unwrap(), 1);
        let reclaimed = queue::claim_next(&pool, "replacement-worker")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reclaimed.id, run.id);
        let result = super::super::run(&pool, &registry, LIMITS, reclaimed, &UnexpectedCredential)
            .await
            .unwrap();
        assert!(
            matches!(result, Outcome::Failed(message) if message.contains("result is unknown and it was not repeated"))
        );
        assert_eq!(states(&pool, run.id).await["ssh"].attempts, 1);
    }
}
