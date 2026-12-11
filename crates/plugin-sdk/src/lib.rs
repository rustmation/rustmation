//! SDK for custom Rustmation nodes compiled to WASM components.
//!
//! The contract is `wit/node.wit` (world `plugin`). Plugin authors generate
//! guest bindings from it (e.g. with `wit-bindgen`); the worker hosts the
//! component with wasmtime and adapts it to `rustmation_nodes::Node`.

/// Path of the WIT package, relative to this crate.
pub const WIT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/wit");

#[cfg(feature = "guest")]
pub mod guest {
    wit_bindgen::generate!({
        path: "wit",
        world: "plugin",
        pub_export_macro: true,
        generate_all,
    });

    pub use rustmation::node::types::{Context, Descriptor, NodeError, NodeResult, PortItems};

    pub fn parse_config(ctx: &Context) -> Result<serde_json::Value, NodeError> {
        serde_json::from_str(&ctx.config).map_err(|error| NodeError::Config(error.to_string()))
    }

    pub fn main(items: Vec<serde_json::Value>) -> Result<NodeResult, NodeError> {
        let items = serde_json::to_string(&items)
            .map_err(|error| NodeError::Execution(error.to_string()))?;
        Ok(NodeResult::Output(vec![PortItems {
            port: "main".into(),
            items,
        }]))
    }
}
