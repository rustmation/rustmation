use std::{borrow::Cow, cell::RefCell, collections::HashSet, rc::Rc};

use html5ever::{
    Attribute, ExpandedName, QualName, parse_document,
    tendril::{StrTendril, TendrilSink},
    tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink},
};
use serde_json::Value;

use super::{Entries, MarkupBudget, ParseResult, check_depth, object};

const DOCUMENT: usize = 0;
const DISCARDED: usize = 1;

pub(super) fn parse(text: &str) -> ParseResult {
    let mut parser = parse_document(Sink::default(), Default::default());
    // Stop feeding tokens once the sink reports a limit. Split at character
    // boundaries so neither partial UTF-8 nor a partial document is returned.
    let mut remaining = text;
    while !remaining.is_empty() {
        let end = remaining.floor_char_boundary(4096);
        let (chunk, rest) = remaining.split_at(end);
        parser.process(StrTendril::from(chunk));
        if let Some(error) = &parser.tokenizer.sink.sink.0.borrow().error {
            return Err(error.clone());
        }
        remaining = rest;
    }
    parser.finish()
}

#[derive(Clone)]
struct Handle {
    index: usize,
    name: Option<Rc<QualName>>,
    template: Option<usize>,
    integration_point: bool,
}

impl Handle {
    fn plain(index: usize) -> Self {
        Self {
            index,
            name: None,
            template: None,
            integration_point: false,
        }
    }
}

#[derive(Default)]
enum Content {
    #[default]
    Omitted,
    Text(StrTendril),
    Element(Handle, Vec<Attribute>),
}

#[derive(Default)]
struct TreeNode {
    content: Content,
    attribute_names: Option<HashSet<QualName>>,
    parent: Option<usize>,
    first: Option<usize>,
    last: Option<usize>,
    previous: Option<usize>,
    next: Option<usize>,
}

struct Document {
    nodes: Vec<TreeNode>,
    entries: Entries,
    line: u64,
    error: Option<String>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            nodes: vec![TreeNode::default(), TreeNode::default()],
            entries: Entries::default(),
            line: 1,
            error: None,
        }
    }
}

impl Document {
    fn check(&mut self, result: Result<(), &'static str>) -> bool {
        if let Err(error) = result {
            self.error
                .get_or_insert_with(|| format!("{error} at line {}", self.line));
        }
        self.error.is_none()
    }

    fn count(&mut self, entries: usize) -> bool {
        let result = self.entries.add(entries);
        self.check(result)
    }

    fn add(&mut self, content: Content) -> usize {
        let index = self.nodes.len();
        self.nodes.push(TreeNode {
            content,
            ..Default::default()
        });
        index
    }

    fn detach(&mut self, index: usize) {
        let node = &mut self.nodes[index];
        let Some(parent) = node.parent.take() else {
            return;
        };
        let previous = node.previous.take();
        let next = node.next.take();
        if let Some(previous) = previous {
            self.nodes[previous].next = next;
        } else {
            self.nodes[parent].first = next;
        }
        if let Some(next) = next {
            self.nodes[next].previous = previous;
        } else {
            self.nodes[parent].last = previous;
        }
    }

    fn insert(&mut self, parent: usize, before: Option<usize>, child: NodeOrText<Handle>) {
        if self.error.is_some() {
            return;
        }
        let previous = match before {
            Some(next) => self.nodes[next].previous,
            None => self.nodes[parent].last,
        };
        let index = match child {
            NodeOrText::AppendNode(handle) => {
                if before == Some(handle.index) {
                    return;
                }
                self.detach(handle.index);
                handle.index
            }
            NodeOrText::AppendText(text) => {
                if let Some(previous) = previous
                    && let Content::Text(value) = &mut self.nodes[previous].content
                {
                    value.push_tendril(&text);
                    return;
                }
                if !self.count(1) {
                    return;
                }
                self.add(Content::Text(text))
            }
        };
        if matches!(self.nodes[index].content, Content::Element(..)) {
            let mut cursor = Some(parent);
            let mut depth = 1;
            while let Some(ancestor) = cursor {
                if ancestor == index {
                    self.error = Some("invalid HTML tree".into());
                    return;
                }
                if matches!(self.nodes[ancestor].content, Content::Element(..)) {
                    depth += 1;
                }
                if !self.check(check_depth(depth)) {
                    return;
                }
                cursor = self.nodes[ancestor].parent;
            }
        }
        // Moving an existing node may have changed the neighboring links.
        let previous = match before {
            Some(next) => self.nodes[next].previous,
            None => self.nodes[parent].last,
        };
        let node = &mut self.nodes[index];
        node.parent = Some(parent);
        node.previous = previous;
        node.next = before;
        if let Some(previous) = previous {
            self.nodes[previous].next = Some(index);
        } else {
            self.nodes[parent].first = Some(index);
        }
        if let Some(next) = before {
            self.nodes[next].previous = Some(index);
        } else {
            self.nodes[parent].last = Some(index);
        }
    }

    fn children(
        &self,
        parent: usize,
        depth: usize,
        budget: &mut MarkupBudget,
    ) -> ParseResult<Vec<Value>> {
        let mut children = Vec::new();
        let mut cursor = self.nodes[parent].first;
        while let Some(index) = cursor {
            let node = &self.nodes[index];
            cursor = node.next;
            match &node.content {
                Content::Omitted => {}
                Content::Text(text) => children.push(budget.text(text)?),
                Content::Element(handle, attrs) => {
                    // The HTML adoption-agency algorithm can move an entire subtree.
                    check_depth(depth + 1)?;
                    let name = handle.name.as_ref().expect("element has a name");
                    let attrs = attrs
                        .iter()
                        .map(|attribute| {
                            budget.attribute(
                                &attribute.name.local,
                                namespace(&attribute.name),
                                &attribute.value,
                            )
                        })
                        .collect::<ParseResult<_>>()?;
                    let descendants =
                        self.children(handle.template.unwrap_or(index), depth + 1, budget)?;
                    children.push(budget.element(
                        &name.local,
                        namespace(name),
                        attrs,
                        descendants,
                    )?);
                }
            }
        }
        Ok(children)
    }
}

fn namespace(name: &QualName) -> Option<&str> {
    (!name.ns.is_empty()).then_some(&name.ns)
}

#[derive(Default)]
struct Sink(RefCell<Document>);

impl TreeSink for Sink {
    type Handle = Handle;
    type Output = ParseResult;
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) -> Self::Output {
        let document = self.0.into_inner();
        if let Some(error) = document.error {
            return Err(error);
        }
        let children = document.children(DOCUMENT, 0, &mut MarkupBudget::default())?;
        Ok(object([("children", Value::Array(children))]))
    }

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        Handle::plain(DOCUMENT)
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        target.name.as_ref().expect("element has a name").expanded()
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        let mut document = self.0.borrow_mut();
        let name = Some(Rc::new(name));
        let integration_point = flags.mathml_annotation_xml_integration_point;
        if !document.count(1 + attrs.len() + usize::from(flags.template)) {
            return Handle {
                index: DISCARDED,
                name,
                template: flags.template.then_some(DISCARDED),
                integration_point,
            };
        }
        let template = flags.template.then(|| document.add(Content::Omitted));
        let handle = Handle {
            index: document.nodes.len(),
            name,
            template,
            integration_point,
        };
        document.add(Content::Element(handle.clone(), attrs));
        if let Some(template) = template {
            document.nodes[template].parent = Some(handle.index);
        }
        handle
    }

    fn create_comment(&self, _: StrTendril) -> Handle {
        let mut document = self.0.borrow_mut();
        if document.count(1) {
            return Handle::plain(document.add(Content::Omitted));
        }
        Handle::plain(DISCARDED)
    }

    fn create_pi(&self, _: StrTendril, data: StrTendril) -> Handle {
        self.create_comment(data)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.0.borrow_mut().insert(parent.index, None, child);
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        previous: &Handle,
        child: NodeOrText<Handle>,
    ) {
        let mut document = self.0.borrow_mut();
        match document.nodes[element.index].parent {
            Some(parent) => document.insert(parent, Some(element.index), child),
            None => document.insert(previous.index, None, child),
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &Handle) -> Handle {
        Handle::plain(target.template.expect("template has a fragment"))
    }

    fn same_node(&self, left: &Handle, right: &Handle) -> bool {
        left.index == right.index
    }

    fn set_quirks_mode(&self, _: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        let mut document = self.0.borrow_mut();
        if let Some(parent) = document.nodes[sibling.index].parent {
            document.insert(parent, Some(sibling.index), child);
        }
    }

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        let mut document = self.0.borrow_mut();
        if !document.count(attrs.len()) {
            return;
        }
        let node = &mut document.nodes[target.index];
        if let Content::Element(_, existing) = &mut node.content {
            let names = node.attribute_names.get_or_insert_with(|| {
                existing
                    .iter()
                    .map(|attribute| attribute.name.clone())
                    .collect()
            });
            for attribute in attrs {
                if names.insert(attribute.name.clone()) {
                    existing.push(attribute);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.0.borrow_mut().detach(target.index);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        if self.same_node(node, new_parent) {
            return;
        }
        let mut document = self.0.borrow_mut();
        while document.error.is_none() {
            let Some(first) = document.nodes[node.index].first else {
                break;
            };
            document.insert(
                new_parent.index,
                None,
                NodeOrText::AppendNode(Handle::plain(first)),
            );
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, target: &Handle) -> bool {
        target.integration_point
    }

    fn set_current_line(&self, line: u64) {
        self.0.borrow_mut().line = line;
    }
}
