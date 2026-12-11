function descriptors() {
  return [{
    kind: "example.javascript",
    displayName: "JavaScript plugin example",
    category: "Examples",
    description: "Adds a greeting to incoming items.",
    icon: "message-square",
    inputs: ["main"],
    outputs: ["main"],
    dynamicOutputs: false,
    configSchema: JSON.stringify({ fields: [] }),
  }];
}

function execute(_kind, context) {
  const main = context.inputs.find(({ port }) => port === "main");
  const items = JSON.parse(main?.items ?? "[]");
  return {
    tag: "output",
    val: [{ port: "main", items: JSON.stringify(items.map(item => ({ ...item, greeting: "Hello from JavaScript" }))) }],
  };
}

export const node = { descriptors, outputPorts: () => ["main"], execute };
