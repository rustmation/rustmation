import json

from wit.exports.rustmation.node_v0_2 import node
from wit.imports.rustmation.node_v0_2.types import Descriptor, NodeResult_Output, PortItems


@node.guest
class Greeting:
    def descriptors(self):
        return [
            Descriptor(
                kind="example.python",
                display_name="Python plugin example",
                category="Examples",
                description="Adds a greeting to incoming items.",
                icon="message-square",
                inputs=["main"],
                outputs=["main"],
                dynamic_outputs=False,
                config_schema=json.dumps({"fields": []}),
            )
        ]

    def output_ports(self, kind, config):
        return ["main"]

    def execute(self, kind, context):
        main = next((entry.items for entry in context.inputs if entry.port == "main"), "[]")
        items = [dict(item, greeting="Hello from Python") for item in json.loads(main)]
        return NodeResult_Output([PortItems("main", json.dumps(items))])
