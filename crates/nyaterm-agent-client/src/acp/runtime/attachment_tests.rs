use crate::acp::AgentError;

#[test]
fn image_capabilities_gate_the_complete_prompt_without_dropping_attachments() {
    use nyaterm_core::ai::attachments::prepared;
    let attachments = vec![
        prepared(
            "text".into(),
            "config.txt".into(),
            "text/plain",
            b"private-test-body".to_vec(),
        ),
        prepared(
            "image".into(),
            "screen.png".into(),
            "image/png",
            b"fixture-image".to_vec(),
        ),
    ];
    assert!(matches!(
        super::attachment_prompt("question".into(), &attachments, false),
        Err(AgentError::UnsupportedImage)
    ));
    let prompt = super::attachment_prompt("question".into(), &attachments, true).unwrap();
    assert_eq!(prompt.len(), 3);
    assert!(
        prompt[1]["text"]
            .as_str()
            .unwrap()
            .contains("private-test-body")
    );
    assert_eq!(prompt[2]["type"], "image");
    assert_eq!(prompt[2]["mimeType"], "image/png");
    assert_eq!(prompt[2]["data"], "Zml4dHVyZS1pbWFnZQ==");
    super::decode::<agent_client_protocol::v1::schema::PromptRequest>(
        serde_json::json!({"sessionId":"s", "prompt":prompt}),
    )
    .unwrap();
    let text_only = super::attachment_prompt(String::new(), &attachments[..1], false).unwrap();
    assert_eq!(text_only.len(), 2);
}
