//! CI only. The fixture has no credentials or production endpoints.
use clipd_sync::envelope::Envelope;
use clipd_sync::relay::{DeviceKey, RelayPushItem};
use clipd_sync::relay_link::RelayConn;

#[tokio::test]
#[ignore = "requires the disposable local CI relay"]
async fn container_restart() {
    let key = DeviceKey::from_seed(&[31; 32]).unwrap();
    let relay = RelayConn::new("http://127.0.0.1:8787", "TESTSPACE", "DEV2", key).unwrap();
    let env = Envelope {
        v: 1,
        event_id: "01JTESTEVENT0000000000000A".into(),
        device_id: "DEV2".into(),
        ts: 1,
        nonce: "A".repeat(32),
        ct: "B".repeat(64),
    };
    if std::env::var("FIXTURE_PHASE").unwrap() == "seed" {
        relay
            .register(&DeviceKey::generate(), Some("local-fixture"))
            .await
            .unwrap();
    } else {
        let before = relay.events(0, 10).await.unwrap();
        assert_eq!(before.events.len(), 1);
        assert_eq!(before.events[0].env, env);
    }
    let item = RelayPushItem {
        env: env.clone(),
        tag: Some("tagtagtagtagtagtagtagt".into()),
        kind: Some("ClipAdded".into()),
        blob: None,
    };
    let pushed = relay.push(vec![item]).await.unwrap();
    assert_eq!(pushed.head_seq, 1);
    let page = relay.events(0, 10).await.unwrap();
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0].env, env);
}
