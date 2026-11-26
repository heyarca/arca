use serde_json::{json, Value as V};
use wasm_bindgen::prelude::*;

#[cfg(feature = "markdown-rs")]
mod candidate {
    use super::*;
    use markdown::{mdast::{Node, AlignKind}, ParseOptions};
    fn tree(nodes: &[Node]) -> Vec<V> {
        nodes.iter().filter_map(|n| Some(match n {
            Node::Heading(x) => json!(["heading", x.depth]),
            Node::Paragraph(_) => json!(["paragraph"]),
            Node::Blockquote(_) => json!(["quote"]),
            Node::Code(_) => json!(["code"]),
            Node::ThematicBreak(_) => json!(["divider"]),
            Node::Html(_) => json!(["html"]),
            Node::Table(x) => json!(["table", x.align.len(), x.align.iter().map(|a| match a { AlignKind::Center => "center", AlignKind::Right => "trailing", _ => "leading" }).collect::<Vec<_>>(), x.children.len()-1]),
            Node::List(x) => json!(["list", x.start, x.children.iter().map(|node| match node {Node::ListItem(i) => json!([i.checked, tree(&i.children)]), _=>unreachable!()}).collect::<Vec<_>>()]),
            Node::Definition(_) | Node::FootnoteDefinition(_) => return None,
            _ => json!(["unsupported"]),
        })).collect()
    }
    pub fn parse(s: &str) -> Vec<V> { tree(markdown::to_mdast(s, &ParseOptions::gfm()).unwrap().children().unwrap()) }
}
#[cfg(feature = "comrak")]
mod candidate {
    use super::*;
    use comrak::{nodes::{AstNode, NodeValue as N, ListType, TableAlignment}, Arena, Options};
    fn tree<'a>(node: &'a AstNode<'a>) -> Vec<V> {
        node.children().filter_map(|n| Some(match &n.data.borrow().value {
            N::Heading(x) => json!(["heading", x.level]),
            N::Paragraph => json!(["paragraph"]),
            N::BlockQuote => json!(["quote"]),
            N::CodeBlock(_) => json!(["code"]),
            N::ThematicBreak(_) => json!(["divider"]),
            N::HtmlBlock(_) => json!(["html"]),
            N::Table(x) => json!(["table", x.alignments.len(), x.alignments.iter().map(|a| match a { TableAlignment::Center => "center", TableAlignment::Right => "trailing", _ => "leading" }).collect::<Vec<_>>(), n.children().count()-1]),
            N::List(x) => json!(["list", (x.list_type == ListType::Ordered).then_some(x.start), n.children().map(|i| {
                let checked=match &i.data.borrow().value { N::TaskItem(t)=>Some(t.symbol.is_some()), _=>None };
                json!([checked,tree(i)])
            }).collect::<Vec<_>>()]),
            N::FootnoteDefinition(_) => return None,
            _ => json!(["unsupported"]),
        })).collect()
    }
    pub fn parse(s: &str) -> Vec<V> {
        let mut opts=Options::default(); opts.extension.table=true; opts.extension.tasklist=true; opts.extension.autolink=true; opts.extension.strikethrough=true;
        tree(comrak::parse_document(&Arena::new(),s,&opts))
    }
}
#[cfg(feature = "pulldown-cmark")]
mod candidate {
    use super::*;
    use pulldown_cmark::{Parser, Options, Event as E, Tag as T, Alignment};
    struct Node { own:V, children:Vec<Node>, checked:Option<bool> }
    fn collect(nodes:Vec<Node>) -> Vec<V> { nodes.into_iter().filter_map(|n| {
        match n.own[0].as_str()? {
            "list"=>Some(json!(["list",n.own[1],n.children.into_iter().map(|i| json!([i.checked,collect(i.children)])).collect::<Vec<_>>() ])),
            "table"=>Some(json!(["table",n.own[1].as_array().unwrap().len(),n.own[1],n.children.iter().filter(|x| x.own[0]=="row").count()])),
            _=>Some(n.own),
        }
    }).collect() }
    fn ensure_tight_paragraph(n: &mut Node) {
        if n.own[0]=="item" && n.children.last().is_none_or(|child| child.own[0]!="paragraph") {
            n.children.push(Node{own:json!(["paragraph"]),children:Vec::new(),checked:None});
        }
    }
    pub fn parse(s: &str) -> Vec<V> {
        let opt=Options::ENABLE_GFM | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
        let mut stack=vec![Node{own:V::Null,children:Vec::new(),checked:None}];
        for event in Parser::new_ext(s,opt) {
            match event {
                E::Start(t) => {
                    if matches!(t, T::Emphasis | T::Strong | T::Strikethrough | T::Link{..} | T::Image{..}) {
                        ensure_tight_paragraph(stack.last_mut().unwrap());
                    }
                    let own=match t {
                        T::Paragraph=>json!(["paragraph"]), T::Heading{level,..}=>json!(["heading",level as u8]), T::BlockQuote(_)=>json!(["quote"]), T::CodeBlock(_)=>json!(["code"]), T::HtmlBlock=>json!(["html"]), T::List(start)=>json!(["list",start]), T::Item=>json!(["item"]), T::Table(a)=>json!(["table", a.iter().map(|x| match x {Alignment::Center=>"center", Alignment::Right=>"trailing", _=>"leading"}).collect::<Vec<_>>()]), T::TableRow=>json!(["row"]), _=>V::Null,
                    };
                    stack.push(Node{own,children:Vec::new(),checked:None});
                }
                E::End(t) => {
                    let n=stack.pop().unwrap();
                    let parent=stack.last_mut().unwrap();
                    if !n.own.is_null() { parent.children.push(n); }
                    let _=t;
                }
                E::TaskListMarker(state) => if let Some(i)=stack.iter_mut().rev().find(|i| i.own[0]=="item") {i.checked=Some(state);},
                E::Rule => stack.last_mut().unwrap().children.push(Node{own:json!(["divider"]),children:Vec::new(),checked:None}),
                E::Text(_) | E::Code(_) | E::InlineHtml(_) => {
                    ensure_tight_paragraph(stack.last_mut().unwrap());
                }
                _=>(),
            }
        }
        collect(stack.pop().unwrap().children)
    }
}
#[wasm_bindgen]
pub fn shape(source:&str)->String { serde_json::to_string(&candidate::parse(source)).unwrap() }
