use std::collections::{HashMap, VecDeque};

use crate::css::parse_selector_str;
use crate::dom::{Attribute, Document, Namespace, NodeData, NodeId, intern_attr_name};
use crate::js::parser::JsParser;
use crate::js::value::{HeapObject, JsValue};
use crate::js::vm::{HostBridge, Vm};
use crate::parse_html_fragment;

/// Environnement d'exécution JavaScript complet connecté au DOM (`Document`) + Event Loop.
pub struct JsRuntime {
    pub document: Document,
    pub vm: Vm,
    pub dom_mutated: bool,
    event_listeners: HashMap<(NodeId, String), Vec<JsValue>>,
    macrotasks: VecDeque<(JsValue, Vec<JsValue>)>,
}

struct RuntimeHost<'a> {
    document: &'a mut Document,
    dom_mutated: &'a mut bool,
    event_listeners: &'a mut HashMap<(NodeId, String), Vec<JsValue>>,
    macrotasks: &'a mut VecDeque<(JsValue, Vec<JsValue>)>,
}

impl JsRuntime {
    /// Crée un nouveau runtime JS attaché à un `Document`.
    pub fn new(document: Document) -> Self {
        let mut vm = Vm::new();

        // Exposer `document` et `setTimeout`
        let mut doc_obj = HashMap::new();
        for method in [
            "getElementById",
            "querySelector",
            "querySelectorAll",
            "createElement",
        ] {
            let fn_name = format!("__doc_{method}");
            vm.register_host_fn(&fn_name);
            if let Some(f) = vm.get_global(&fn_name) {
                doc_obj.insert(method.to_string(), f);
            }
        }
        if let Some(body_id) = find_tag_id(&document, "body") {
            doc_obj.insert("body".to_string(), JsValue::DomNode(body_id));
        }
        let doc_ref = vm.heap.alloc(HeapObject::Object(doc_obj));
        vm.define_global("document", JsValue::Object(doc_ref));

        vm.register_host_fn("setTimeout");

        Self {
            document,
            vm,
            dom_mutated: false,
            event_listeners: HashMap::new(),
            macrotasks: VecDeque::new(),
        }
    }

    /// Parse et exécute un script JS dans le contexte du document.
    pub fn run_script(&mut self, source: &str) -> Result<JsValue, String> {
        let program = JsParser::parse(source)?;
        let mut host = RuntimeHost {
            document: &mut self.document,
            dom_mutated: &mut self.dom_mutated,
            event_listeners: &mut self.event_listeners,
            macrotasks: &mut self.macrotasks,
        };
        let res = self.vm.execute(&program, &mut host)?;
        self.drain_macrotasks()?;
        Ok(res)
    }

    /// Extrait et exécute tous les `<script>` présents dans le `Document`.
    pub fn run_document_scripts(&mut self) -> Result<(), String> {
        let mut scripts = Vec::new();
        collect_script_texts(&self.document, self.document.root, &mut scripts);
        for code in scripts {
            self.run_script(&code)?;
        }
        Ok(())
    }

    /// Déclenche un événement DOM (ex. `"click"`) sur `node_id` et vide la boucle d'événements.
    pub fn dispatch_event(&mut self, node_id: NodeId, event_name: &str) -> Result<(), String> {
        let listeners = self
            .event_listeners
            .get(&(node_id, event_name.to_string()))
            .cloned()
            .unwrap_or_default();

        if listeners.is_empty() {
            return Ok(());
        }

        let mut evt_map = HashMap::new();
        evt_map.insert("type".to_string(), JsValue::String(event_name.to_string()));
        evt_map.insert("target".to_string(), JsValue::DomNode(node_id));
        let evt_obj = JsValue::Object(self.vm.heap.alloc(HeapObject::Object(evt_map)));

        for cb in listeners {
            let mut host = RuntimeHost {
                document: &mut self.document,
                dom_mutated: &mut self.dom_mutated,
                event_listeners: &mut self.event_listeners,
                macrotasks: &mut self.macrotasks,
            };
            let _ = self.vm.call_value(cb, vec![evt_obj.clone()], &mut host)?;
            self.vm.drain_microtasks(&mut host)?;
        }
        self.drain_macrotasks()?;
        Ok(())
    }

    /// Vide toutes les macro-tâches (`setTimeout`) et micro-tâches (`Promise.then` / `queueMicrotask`).
    pub fn drain_macrotasks(&mut self) -> Result<(), String> {
        loop {
            let mut host = RuntimeHost {
                document: &mut self.document,
                dom_mutated: &mut self.dom_mutated,
                event_listeners: &mut self.event_listeners,
                macrotasks: &mut self.macrotasks,
            };
            self.vm.drain_microtasks(&mut host)?;
            let Some((cb, args)) = self.macrotasks.pop_front() else {
                break;
            };
            let mut host = RuntimeHost {
                document: &mut self.document,
                dom_mutated: &mut self.dom_mutated,
                event_listeners: &mut self.event_listeners,
                macrotasks: &mut self.macrotasks,
            };
            let _ = self.vm.call_value(cb, args, &mut host)?;
            self.vm.drain_microtasks(&mut host)?;
        }
        Ok(())
    }
}

impl<'a> HostBridge for RuntimeHost<'a> {
    fn get_dom_property(
        &mut self,
        node: NodeId,
        prop: &str,
        _vm: &mut Vm,
    ) -> Result<JsValue, String> {
        let n = self.document.get(node);
        match prop {
            "id" => Ok(JsValue::String(
                n.get_attribute("id").unwrap_or_default().to_string(),
            )),
            "tagName" => Ok(JsValue::String(
                n.tag_name().unwrap_or_default().to_ascii_uppercase(),
            )),
            "textContent" => Ok(JsValue::String(collect_text_content(self.document, node))),
            "innerHTML" => Ok(JsValue::String(serialize_inner_html(self.document, node))),
            _ => Ok(JsValue::Undefined),
        }
    }

    fn set_dom_property(
        &mut self,
        node: NodeId,
        prop: &str,
        value: JsValue,
        _vm: &mut Vm,
    ) -> Result<(), String> {
        let text = value.to_js_string();
        match prop {
            "textContent" => {
                self.document.clear_children(node);
                if !text.is_empty() {
                    let txt = self.document.create_text(&text);
                    self.document.append_child(node, txt);
                }
                *self.dom_mutated = true;
            }
            "innerHTML" => {
                let tag = self
                    .document
                    .get(node)
                    .tag_name()
                    .unwrap_or("div")
                    .to_string();
                let ns = self
                    .document
                    .get(node)
                    .namespace()
                    .unwrap_or(Namespace::Html);
                let (frag, _) = parse_html_fragment(&tag, ns, &text);
                self.document.clear_children(node);
                if let Some(html_wrapper) = frag.first_child(frag.root) {
                    copy_subtree(&frag, html_wrapper, self.document, node);
                }
                *self.dom_mutated = true;
            }
            "id" => {
                set_dom_attr(self.document, node, "id", &text);
                *self.dom_mutated = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn call_dom_method(
        &mut self,
        node: NodeId,
        method: &str,
        args: Vec<JsValue>,
        vm: &mut Vm,
    ) -> Result<JsValue, String> {
        match method {
            "getAttribute" => {
                let name = args.first().map_or(String::new(), JsValue::to_js_string);
                match self.document.get(node).get_attribute(&name) {
                    Some(v) => Ok(JsValue::String(v.to_string())),
                    None => Ok(JsValue::Null),
                }
            }
            "setAttribute" => {
                let name = args.first().map_or(String::new(), JsValue::to_js_string);
                let val = args.get(1).map_or(String::new(), JsValue::to_js_string);
                set_dom_attr(self.document, node, &name, &val);
                *self.dom_mutated = true;
                Ok(JsValue::Undefined)
            }
            "appendChild" => {
                if let Some(JsValue::DomNode(child_id)) = args.first() {
                    self.document.append_child(node, *child_id);
                    *self.dom_mutated = true;
                    Ok(JsValue::DomNode(*child_id))
                } else {
                    Ok(JsValue::Undefined)
                }
            }
            "addEventListener" => {
                let evt = args.first().map_or(String::new(), JsValue::to_js_string);
                if let Some(cb) = args.get(1).cloned() {
                    self.event_listeners
                        .entry((node, evt))
                        .or_default()
                        .push(cb);
                }
                Ok(JsValue::Undefined)
            }
            "querySelector" => {
                let sel_str = args.first().map_or(String::new(), JsValue::to_js_string);
                let Ok(sel) = parse_selector_str(&sel_str) else {
                    return Ok(JsValue::Null);
                };
                if let Some(found) = find_first_matching(self.document, node, &sel, false) {
                    Ok(JsValue::DomNode(found))
                } else {
                    Ok(JsValue::Null)
                }
            }
            "querySelectorAll" => {
                let sel_str = args.first().map_or(String::new(), JsValue::to_js_string);
                let mut matches = Vec::new();
                if let Ok(sel) = parse_selector_str(&sel_str) {
                    collect_all_matching(self.document, node, &sel, false, &mut matches);
                }
                let arr = vm.heap.alloc(HeapObject::Array(
                    matches.into_iter().map(JsValue::DomNode).collect(),
                ));
                Ok(JsValue::Object(arr))
            }
            _ => Err(format!("méthode DOM inconnue: {method}")),
        }
    }

    fn call_host_fn(
        &mut self,
        name: &str,
        args: Vec<JsValue>,
        vm: &mut Vm,
    ) -> Result<JsValue, String> {
        match name {
            "__doc_getElementById" => {
                let target_id = args.first().map_or(String::new(), JsValue::to_js_string);
                Ok(find_by_id(self.document, self.document.root, &target_id)
                    .map_or(JsValue::Null, JsValue::DomNode))
            }
            "__doc_querySelector" => {
                let sel_str = args.first().map_or(String::new(), JsValue::to_js_string);
                let Ok(sel) = parse_selector_str(&sel_str) else {
                    return Ok(JsValue::Null);
                };
                Ok(
                    find_first_matching(self.document, self.document.root, &sel, true)
                        .map_or(JsValue::Null, JsValue::DomNode),
                )
            }
            "__doc_querySelectorAll" => {
                let sel_str = args.first().map_or(String::new(), JsValue::to_js_string);
                let mut matches = Vec::new();
                if let Ok(sel) = parse_selector_str(&sel_str) {
                    collect_all_matching(
                        self.document,
                        self.document.root,
                        &sel,
                        true,
                        &mut matches,
                    );
                }
                let arr = vm.heap.alloc(HeapObject::Array(
                    matches.into_iter().map(JsValue::DomNode).collect(),
                ));
                Ok(JsValue::Object(arr))
            }
            "__doc_createElement" => {
                let tag = args
                    .first()
                    .map_or_else(|| "div".to_string(), JsValue::to_js_string)
                    .to_ascii_lowercase();
                let id = self.document.create_element(&tag, Vec::new());
                Ok(JsValue::DomNode(id))
            }
            "setTimeout" => {
                if let Some(cb) = args.into_iter().next() {
                    self.macrotasks.push_back((cb, Vec::new()));
                }
                Ok(JsValue::Number(0.0))
            }
            _ => Err(format!("fonction hôte inconnue: {name}")),
        }
    }
}

fn collect_script_texts(doc: &Document, node: NodeId, out: &mut Vec<String>) {
    if doc.get(node).tag_name() == Some("script") {
        let mut code = String::new();
        for child in doc.children(node) {
            if let Some(t) = doc.node_text(child) {
                code.push_str(t);
            }
        }
        if !code.trim().is_empty() {
            out.push(code);
        }
        return;
    }
    for child in doc.children(node) {
        collect_script_texts(doc, child, out);
    }
}

fn find_tag_id(doc: &Document, tag: &str) -> Option<NodeId> {
    let mut stack = vec![doc.root];
    while let Some(id) = stack.pop() {
        if doc.get(id).tag_name() == Some(tag) {
            return Some(id);
        }
        let children: Vec<_> = doc.children(id).collect();
        for c in children.into_iter().rev() {
            stack.push(c);
        }
    }
    None
}

fn find_by_id(doc: &Document, node: NodeId, target_id: &str) -> Option<NodeId> {
    if doc.get(node).get_attribute("id") == Some(target_id) {
        return Some(node);
    }
    for child in doc.children(node) {
        if let Some(found) = find_by_id(doc, child, target_id) {
            return Some(found);
        }
    }
    None
}

fn find_first_matching(
    doc: &Document,
    node: NodeId,
    sel: &crate::css::SelectorList,
    include_self: bool,
) -> Option<NodeId> {
    if include_self
        && matches!(doc.get(node).data, NodeData::Element { .. })
        && sel.matches(doc, node)
    {
        return Some(node);
    }
    for child in doc.children(node) {
        if let Some(found) = find_first_matching(doc, child, sel, true) {
            return Some(found);
        }
    }
    None
}

fn collect_all_matching(
    doc: &Document,
    node: NodeId,
    sel: &crate::css::SelectorList,
    include_self: bool,
    out: &mut Vec<NodeId>,
) {
    if include_self
        && matches!(doc.get(node).data, NodeData::Element { .. })
        && sel.matches(doc, node)
    {
        out.push(node);
    }
    for child in doc.children(node) {
        collect_all_matching(doc, child, sel, true, out);
    }
}

fn collect_text_content(doc: &Document, node: NodeId) -> String {
    let mut out = String::new();
    collect_text_recursive(doc, node, &mut out);
    out
}

fn collect_text_recursive(doc: &Document, node: NodeId, out: &mut String) {
    if let Some(t) = doc.node_text(node) {
        out.push_str(t);
        return;
    }
    for child in doc.children(node) {
        collect_text_recursive(doc, child, out);
    }
}

fn serialize_inner_html(doc: &Document, node: NodeId) -> String {
    let mut out = String::new();
    for child in doc.children(node) {
        serialize_node_html(doc, child, &mut out);
    }
    out
}

fn serialize_node_html(doc: &Document, node: NodeId, out: &mut String) {
    match &doc.get(node).data {
        NodeData::Text(span) => out.push_str(doc.text_slice(*span)),
        NodeData::Comment(c) => {
            out.push_str("<!--");
            out.push_str(c);
            out.push_str("-->");
        }
        NodeData::Element {
            tag_name,
            attributes,
            ..
        } => {
            out.push('<');
            out.push_str(tag_name);
            for attr in attributes {
                out.push(' ');
                out.push_str(&attr.name);
                out.push_str("=\"");
                out.push_str(&attr.value);
                out.push('"');
            }
            out.push('>');
            for child in doc.children(node) {
                serialize_node_html(doc, child, out);
            }
            out.push_str("</");
            out.push_str(tag_name);
            out.push('>');
        }
        _ => {}
    }
}

fn set_dom_attr(doc: &mut Document, node: NodeId, name: &str, val: &str) {
    if let NodeData::Element { attributes, .. } = &mut doc.get_mut(node).data {
        if let Some(existing) = attributes.iter_mut().find(|a| a.name == name) {
            existing.value = val.to_string();
        } else {
            attributes.push(Attribute {
                name: intern_attr_name(name),
                value: val.to_string(),
            });
        }
    }
}

fn copy_subtree(src: &Document, src_parent: NodeId, dst: &mut Document, dst_parent: NodeId) {
    for child in src.children(src_parent) {
        let new_id = match &src.get(child).data {
            NodeData::Element {
                tag_name,
                namespace,
                attributes,
            } => dst.create_element_ns(tag_name, *namespace, attributes.clone()),
            NodeData::Text(span) => dst.create_text(src.text_slice(*span)),
            NodeData::Comment(c) => dst.create_comment(c.clone()),
            _ => continue,
        };
        dst.append_child(dst_parent, new_id);
        copy_subtree(src, child, dst, new_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_html;

    #[test]
    fn executes_closures_loops_arrays_and_gc() {
        let (doc, _) = parse_html("<!DOCTYPE html><html><body></body></html>");
        let mut rt = JsRuntime::new(doc);

        let res = rt
            .run_script(
                r#"
                function makeCounter(start) {
                    let count = start;
                    return () => {
                        count += 1;
                        return count;
                    };
                }
                const next = makeCounter(10);
                next();
                const val = next();

                let sum = 0;
                const nums = [1, 2, 3, 4].map(x => x * 2);
                for (let n of nums) {
                    sum += n;
                }
                sum + val;
                "#,
            )
            .unwrap();
        // nums = [2, 4, 6, 8] -> sum = 20; val = 12 => 32
        assert_eq!(res, JsValue::Number(32.0));

        // Allouer des objets temporaires puis vérifier que le GC Mark-and-Sweep les libère
        rt.run_script("for (let i = 0; i < 50; i++) { let tmp = { x: i, arr: [1, 2, 3] }; }")
            .unwrap();
        let freed = rt.vm.collect_garbage();
        assert!(freed > 0);
    }

    #[test]
    fn runs_dom_bindings_event_loop_and_click_listener() {
        let (doc, _) = parse_html(
            r##"<!DOCTYPE html>
            <html>
              <body>
                <h1 id="title">Initial</h1>
                <button id="btn">Click</button>
                <script>
                  const title = document.getElementById("title");
                  const btn = document.querySelector("#btn");
                  btn.addEventListener("click", (e) => {
                      title.textContent = "Clicked!";
                      Promise.resolve("micro").then(v => {
                          console.log(e.type, v);
                      });
                  });
                  setTimeout(() => {
                      const span = document.createElement("span");
                      span.innerHTML = "<b>Async</b>";
                      document.body.appendChild(span);
                  }, 0);
                </script>
              </body>
            </html>"##,
        );
        let mut rt = JsRuntime::new(doc);
        rt.run_document_scripts().unwrap();

        let btn_id = find_by_id(&rt.document, rt.document.root, "btn").unwrap();
        rt.dispatch_event(btn_id, "click").unwrap();

        let title_id = find_by_id(&rt.document, rt.document.root, "title").unwrap();
        assert_eq!(collect_text_content(&rt.document, title_id), "Clicked!");
        assert_eq!(rt.vm.console_output, vec!["click micro".to_string()]);
        assert!(rt.dom_mutated);

        let b_id = find_tag_id(&rt.document, "b").unwrap();
        assert_eq!(collect_text_content(&rt.document, b_id), "Async");
    }
}
