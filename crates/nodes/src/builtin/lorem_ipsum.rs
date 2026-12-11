use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::descriptor;
use crate::{
    MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult,
    util::{config, schema},
};

const MAX_PARAGRAPHS: usize = 20;
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const PARAGRAPHS: &[&str] = &[
    "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor \
     incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud \
     exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.",
    "Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu \
     fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa \
     qui officia deserunt mollit anim id est laborum.",
    "Sed ut perspiciatis unde omnis iste natus error sit voluptatem accusantium doloremque \
     laudantium. Nemo enim ipsam voluptatem quia voluptas sit aspernatur aut odit aut fugit.",
    "Quis autem vel eum iure reprehenderit qui in ea voluptate velit esse quam nihil \
     molestiae consequatur? At vero eos et accusamus et iusto odio dignissimos ducimus.",
    "Nam libero tempore, cum soluta nobis est eligendi optio cumque nihil impedit quo minus \
     id quod maxime placeat facere possimus. Omnis voluptas assumenda est, omnis dolor repellendus.",
];

pub struct LoremIpsum;

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Format {
    #[default]
    PlainText,
    Markdown,
}

#[derive(Deserialize)]
#[serde(default)]
struct Config {
    format: Format,
    paragraphs: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            format: Format::PlainText,
            paragraphs: 1,
        }
    }
}

impl Config {
    fn parse(value: &Value) -> Result<Self, NodeError> {
        let cfg: Self = config(value)?;
        if !(1..=MAX_PARAGRAPHS).contains(&cfg.paragraphs) {
            return Err(NodeError::Config(format!(
                "paragraphs must be between 1 and {MAX_PARAGRAPHS}"
            )));
        }
        Ok(cfg)
    }

    fn item(&self) -> Value {
        let mut text = match self.format {
            Format::PlainText => String::new(),
            Format::Markdown => String::from("# Lorem Ipsum\n\n"),
        };
        for (index, paragraph) in PARAGRAPHS.iter().cycle().take(self.paragraphs).enumerate() {
            if index != 0 {
                text.push_str("\n\n");
            }
            text.push_str(paragraph);
        }
        json!({ "text": text, "format": self.format })
    }
}

#[async_trait]
impl Node for LoremIpsum {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.loremIpsum",
            "Lorem Ipsum",
            "Data",
            "Generate placeholder paragraphs as plain text or Markdown.",
            "file-text",
            schema::form(vec![
                schema::select(
                    "format",
                    "Format",
                    &[("plainText", "Plain text"), ("markdown", "Markdown")],
                    "plainText",
                ),
                schema::with(
                    schema::field("paragraphs", "Paragraphs (1–20)", "number"),
                    "default",
                    json!(Config::default().paragraphs),
                ),
            ]),
        )
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        Config::parse(value)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg = Config::parse(ctx.config)?;
        let count = ctx.take_main().len();
        if count == 0 {
            return Ok(NodeResult::main(Vec::new()));
        }
        let item = cfg.item();
        // Account for JSON escaping, array separators, and brackets before cloning the item.
        let bytes = (item.to_string().len() + 1)
            .saturating_mul(count)
            .saturating_add(1);
        if bytes > MAX_OUTPUT_BYTES {
            return Err(NodeError::Execution(
                "Lorem Ipsum output exceeds 16 MiB".into(),
            ));
        }

        let mut sources = ctx.output_sources();
        if sources.track() {
            for index in 0..count {
                sources.record(MAIN, (0, index), None);
            }
            ctx.record_sources(sources);
        }
        Ok(NodeResult::main(vec![item; count]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::test_support::{ctx, port};

    #[tokio::test]
    async fn generates_plain_text_by_default() {
        let result = LoremIpsum
            .execute(ctx(&Value::Null, vec![json!({})]))
            .await
            .unwrap();
        assert_eq!(
            port(result, MAIN),
            vec![json!({ "text": PARAGRAPHS[0], "format": "plainText" })]
        );
    }

    #[tokio::test]
    async fn generates_markdown_for_each_input_item() {
        let cfg = json!({ "format": "markdown", "paragraphs": 2 });
        let result = LoremIpsum
            .execute(ctx(&cfg, vec![json!({"id": 1}), json!({"id": 2})]))
            .await
            .unwrap();
        let text = format!("# Lorem Ipsum\n\n{}\n\n{}", PARAGRAPHS[0], PARAGRAPHS[1]);
        assert_eq!(
            port(result, MAIN),
            vec![json!({ "text": text, "format": "markdown" }); 2]
        );
    }

    #[tokio::test]
    async fn rejects_batches_that_exceed_the_output_budget() {
        let cfg = json!({ "paragraphs": MAX_PARAGRAPHS });
        let error = LoremIpsum
            .execute(ctx(&cfg, vec![json!({}); 10_000]))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("output exceeds 16 MiB"));
    }

    #[test]
    fn rejects_invalid_formats_and_counts() {
        for cfg in [
            json!({ "format": "html" }),
            json!({ "paragraphs": 0 }),
            json!({ "paragraphs": MAX_PARAGRAPHS + 1 }),
            json!({ "paragraphs": 1.5 }),
        ] {
            assert!(LoremIpsum.check_config(&cfg).is_err(), "{cfg}");
        }
        assert!(
            LoremIpsum
                .check_config(&json!({ "paragraphs": MAX_PARAGRAPHS }))
                .is_ok()
        );
    }
}
