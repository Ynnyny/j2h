//! Abstract interpretation of a method's operand stack and local variables.
//!
//! The pass walks a method's instructions once, in code order, and keeps a
//! type for every stack slot and local: a class name, a primitive letter, an
//! array with its dimensions, or a constant when the value is a literal
//! string or number. For every call it records the receiver's type and the
//! types and constants of the arguments.
//!
//! This is what lets the rules answer questions the bytecode does not state
//! directly: which class is the third argument of `Registry.register`, which
//! strings built the `Identifier` passed to it, which object a static field
//! was initialised with. It is an approximation: it follows the code as
//! written, merges nothing at branch targets beyond the stack height, and
//! says `Unknown` when it cannot tell. A fact it cannot read is never
//! guessed.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::classfile::{Code, ConstantPool, Cp, Operand, parse_method_descriptor};

/// What is known about one value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Value {
    /// Nothing is known about it.
    Unknown,
    /// The `null` literal.
    Null,
    /// A reference type (internal name, array with `[` dimensions) or a
    /// primitive by its letter.
    Type(String),
    /// A string literal.
    Str(String),
    /// An integer, float, long or double literal, as text.
    Num(String),
    /// The value read from a static field: `owner.name` and the field's
    /// declared type.
    StaticField { field: String, field_type: String },
}

impl Value {
    /// The type of the value, when it is known. A string literal is a
    /// `java/lang/String`.
    pub fn type_name(&self) -> Option<&str> {
        match self {
            Self::Type(t) => Some(t),
            Self::Str(_) => Some("java/lang/String"),
            Self::StaticField { field_type, .. } => Some(field_type),
            _ => None,
        }
    }

    /// The type of the value, as a class name, when it is a reference type.
    pub fn class_name(&self) -> Option<&str> {
        match self {
            Self::Type(t) if !is_primitive(t) => Some(t),
            Self::StaticField { field_type, .. } if !is_primitive(field_type) => {
                Some(field_type)
            }
            _ => None,
        }
    }

    /// The `owner.name` of the static field the value was read from.
    pub fn static_field(&self) -> Option<&str> {
        match self {
            Self::StaticField { field, .. } => Some(field),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    fn wide(&self) -> bool {
        matches!(self, Self::Type(t) if t == "J" || t == "D")
    }
}

fn is_primitive(t: &str) -> bool {
    t.len() == 1 && !t.starts_with('[')
}

/// The type a field or parameter descriptor names: `Ljava/lang/String;`
/// gives `java/lang/String`, `[I` stays `[I`.
pub fn type_of_descriptor(descriptor: &str) -> String {
    if let Some(rest) = descriptor.strip_prefix('[') {
        return format!("[{}", type_of_descriptor(rest));
    }
    descriptor
        .strip_prefix('L')
        .and_then(|s| s.strip_suffix(';'))
        .unwrap_or(descriptor)
        .to_owned()
}

/// The type a `CONSTANT_Class` names. Array classes are stored as descriptors.
fn class_type(cp: &ConstantPool, index: u16) -> String {
    let name = cp.class_name(index).unwrap_or("");
    if name.starts_with('[') {
        type_of_descriptor(name)
    } else {
        type_of_descriptor(name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvokeKind {
    Virtual,
    Special,
    Static,
    Interface,
    Dynamic,
}

/// One call the pass went through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoke {
    pub offset: u32,
    /// The constant pool index of the call.
    pub index: u16,
    pub kind: InvokeKind,
    pub owner: String,
    pub name: String,
    pub descriptor: String,
    /// The receiver, for calls that have one.
    pub receiver: Option<Value>,
    /// The arguments, in declaration order.
    pub args: Vec<Value>,
}

struct Sim<'a> {
    cp: &'a ConstantPool,
    stack: Vec<Value>,
    locals: Vec<Value>,
    /// Stack heights recorded at branch targets.
    heights: HashMap<u32, usize>,
    /// Exception handler entry points and the type they receive.
    handlers: HashMap<u32, String>,
    invokes: Vec<Invoke>,
}

impl Sim<'_> {
    fn pop(&mut self) -> Value {
        self.stack.pop().unwrap_or(Value::Unknown)
    }

    fn popn(&mut self, n: usize) {
        for _ in 0..n {
            self.pop();
        }
    }

    fn push(&mut self, value: Value) {
        self.stack.push(value);
    }

    fn local(&self, index: u16) -> Value {
        self.locals
            .get(index as usize)
            .cloned()
            .unwrap_or(Value::Unknown)
    }

    fn set_local(&mut self, index: u16, value: Value) {
        let wide = value.wide();
        let i = index as usize;
        if self.locals.len() <= i {
            self.locals.resize(i + 1, Value::Unknown);
        }
        self.locals[i] = value;
        if wide {
            if self.locals.len() <= i + 1 {
                self.locals.resize(i + 2, Value::Unknown);
            }
            self.locals[i + 1] = Value::Unknown;
        }
    }

    fn target(&mut self, offset: u32) {
        self.heights.entry(offset).or_insert(self.stack.len());
    }

    fn ldc(&self, index: u16) -> Value {
        match self.cp.get(index) {
            Some(Cp::Integer(v)) => Value::Num(v.to_string()),
            Some(Cp::Float(v)) => Value::Num(v.to_string()),
            Some(Cp::Long(v)) => Value::Num(v.to_string()),
            Some(Cp::Double(v)) => Value::Num(v.to_string()),
            Some(Cp::String(s)) => match self.cp.utf8(*s) {
                Some(text) => Value::Str(text.to_owned()),
                None => Value::Unknown,
            },
            Some(Cp::Class(_)) => Value::Type("java/lang/Class".to_owned()),
            Some(Cp::MethodType(_)) => Value::Type("java/lang/invoke/MethodType".to_owned()),
            Some(Cp::MethodHandle { .. }) => {
                Value::Type("java/lang/invoke/MethodHandle".to_owned())
            }
            Some(Cp::Dynamic { nat, .. }) => self
                .cp
                .name_and_type(*nat)
                .map(|(_, d)| Value::Type(type_of_descriptor(d)))
                .unwrap_or(Value::Unknown),
            _ => Value::Unknown,
        }
    }

    /// Pops the arguments of a call in declaration order.
    fn take_args(&mut self, descriptor: &str) -> Vec<Value> {
        let count = parse_method_descriptor(descriptor).0.len();
        let mut args = vec![Value::Unknown; count];
        for slot in args.iter_mut().rev() {
            *slot = self.pop();
        }
        args
    }

    fn invoke(&mut self, offset: u32, opcode: u8, index: u16) {
        if opcode == 0xba {
            let Some(Cp::InvokeDynamic { nat, .. }) = self.cp.get(index) else {
                return;
            };
            let (name, descriptor) = self.cp.name_and_type(*nat).unwrap_or(("", ""));
            let args = self.take_args(descriptor);
            let (_, ret) = parse_method_descriptor(descriptor);
            self.invokes.push(Invoke {
                offset,
                index,
                kind: InvokeKind::Dynamic,
                owner: String::new(),
                name: name.to_owned(),
                descriptor: descriptor.to_owned(),
                receiver: None,
                args,
            });
            if ret != "V" {
                self.push(Value::Type(type_of_descriptor(&ret)));
            }
            return;
        }
        let Some((owner, name, descriptor)) = self.cp.member_ref(index) else {
            return;
        };
        let kind = match opcode {
            0xb6 => InvokeKind::Virtual,
            0xb7 => InvokeKind::Special,
            0xb8 => InvokeKind::Static,
            _ => InvokeKind::Interface,
        };
        let args = self.take_args(descriptor);
        let receiver = if kind == InvokeKind::Static {
            None
        } else {
            Some(self.pop())
        };
        self.invokes.push(Invoke {
            offset,
            index,
            kind,
            owner: owner.to_owned(),
            name: name.to_owned(),
            descriptor: descriptor.to_owned(),
            receiver: receiver.clone(),
            args,
        });
        // A constructor consumes its receiver and returns nothing: the
        // object reference that stays on the stack is the duplicate the
        // caller made after `new`.
        if name == "<init>" {
            return;
        }
        let (_, ret) = parse_method_descriptor(descriptor);
        if ret != "V" {
            self.push(Value::Type(type_of_descriptor(&ret)));
        }
    }
}

/// Walks a method and returns every call with the types of its receiver and
/// arguments, in code order.
pub fn simulate(
    code: &Code,
    cp: &ConstantPool,
    class: &str,
    descriptor: &str,
    is_static: bool,
) -> Vec<Invoke> {
    let (params, _) = parse_method_descriptor(descriptor);
    let slots = code.max_locals as usize + 2;
    let mut locals = vec![Value::Unknown; slots];
    let mut next = 0usize;
    if !is_static {
        locals[0] = Value::Type(class.to_owned());
        next = 1;
    }
    for param in &params {
        let wide = param == "J" || param == "D";
        if next < locals.len() {
            locals[next] = Value::Type(type_of_descriptor(param));
        }
        next += if wide { 2 } else { 1 };
    }
    let handlers: HashMap<u32, String> = code
        .handlers
        .iter()
        .map(|h| {
            (
                h.handler_pc as u32,
                h.catch_type
                    .clone()
                    .unwrap_or_else(|| "java/lang/Throwable".to_owned()),
            )
        })
        .collect();
    let mut sim = Sim {
        cp,
        stack: Vec::with_capacity(code.max_stack as usize + 2),
        locals,
        heights: HashMap::new(),
        handlers,
        invokes: Vec::new(),
    };
    for insn in &code.instructions {
        let op = insn.opcode;
        let offset = insn.offset;
        if let Some(height) = sim.heights.get(&offset).copied() {
            // A branch arrives here with this stack height. Values below it
            // are whatever the other path left.
            if sim.stack.len() > height {
                sim.stack.truncate(height);
            } else {
                while sim.stack.len() < height {
                    sim.stack.insert(0, Value::Unknown);
                }
            }
        }
        if let Some(catch) = sim.handlers.get(&offset).cloned() {
            sim.stack.clear();
            sim.push(Value::Type(catch));
        }
        let local = match insn.operand {
            Operand::Local(i) => Some(i),
            _ => None,
        };
        match op {
            0x00 => {}
            0x01 => sim.push(Value::Null),
            0x02..=0x08 => sim.push(Value::Type("I".to_owned())),
            0x09 | 0x0a => sim.push(Value::Type("J".to_owned())),
            0x0b..=0x0d => sim.push(Value::Type("F".to_owned())),
            0x0e | 0x0f => sim.push(Value::Type("D".to_owned())),
            0x10 | 0x11 => sim.push(Value::Type("I".to_owned())),
            0x12..=0x14 => {
                let value = insn.cp_index().map(|i| sim.ldc(i)).unwrap_or(Value::Unknown);
                sim.push(value);
            }
            0x15..=0x19 => {
                let value = local.map(|i| sim.local(i)).unwrap_or(Value::Unknown);
                sim.push(value);
            }
            0x1a..=0x1d => sim.push(Value::Type("I".to_owned())),
            0x1e..=0x21 => sim.push(Value::Type("J".to_owned())),
            0x22..=0x25 => sim.push(Value::Type("F".to_owned())),
            0x26..=0x29 => sim.push(Value::Type("D".to_owned())),
            0x2a..=0x2d => {
                let index = (op - 0x2a) as u16;
                let value = sim.local(index);
                sim.push(value);
            }
            0x2e..=0x35 => {
                // Array loads: the element type of the array.
                let array = sim.pop();
                sim.pop();
                let element = match &array {
                    Value::Type(t) if t.starts_with('[') => {
                        Value::Type(type_of_descriptor(&t[1..]))
                    }
                    _ => Value::Unknown,
                };
                sim.push(element);
            }
            0x36..=0x3a => {
                let value = sim.pop();
                if let Some(i) = local {
                    sim.set_local(i, value);
                }
            }
            0x3b..=0x3e => {
                let value = sim.pop();
                sim.set_local((op - 0x3b) as u16, value);
            }
            0x3f..=0x42 => {
                let value = sim.pop();
                sim.set_local((op - 0x3f) as u16, value);
            }
            0x43..=0x46 => {
                let value = sim.pop();
                sim.set_local((op - 0x43) as u16, value);
            }
            0x47..=0x4a => {
                let value = sim.pop();
                sim.set_local((op - 0x47) as u16, value);
            }
            0x4b..=0x4e => {
                let value = sim.pop();
                sim.set_local((op - 0x4b) as u16, value);
            }
            0x4f..=0x56 => sim.popn(3),
            0x57 => {
                sim.pop();
            }
            0x58 => {
                let top = sim.pop();
                if !top.wide() {
                    sim.pop();
                }
            }
            0x59 => {
                let v1 = sim.pop();
                sim.push(v1.clone());
                sim.push(v1);
            }
            0x5a => {
                let v1 = sim.pop();
                let v2 = sim.pop();
                sim.push(v1.clone());
                sim.push(v2);
                sim.push(v1);
            }
            0x5b => {
                let v1 = sim.pop();
                let v2 = sim.pop();
                let v3 = sim.pop();
                sim.push(v1.clone());
                sim.push(v3);
                sim.push(v2);
                sim.push(v1);
            }
            0x5c => {
                let v1 = sim.pop();
                if v1.wide() {
                    sim.push(v1.clone());
                    sim.push(v1);
                } else {
                    let v2 = sim.pop();
                    sim.push(v2.clone());
                    sim.push(v1.clone());
                    sim.push(v2);
                    sim.push(v1);
                }
            }
            0x5d => {
                let v1 = sim.pop();
                if v1.wide() {
                    let v2 = sim.pop();
                    sim.push(v1.clone());
                    sim.push(v2);
                    sim.push(v1);
                } else {
                    let v2 = sim.pop();
                    let v3 = sim.pop();
                    sim.push(v2.clone());
                    sim.push(v1.clone());
                    sim.push(v3);
                    sim.push(v2);
                    sim.push(v1);
                }
            }
            0x5e => {
                let v1 = sim.pop();
                if v1.wide() {
                    let v2 = sim.pop();
                    let v3 = sim.pop();
                    sim.push(v1.clone());
                    sim.push(v3);
                    sim.push(v2);
                    sim.push(v1);
                } else {
                    let v2 = sim.pop();
                    let v3 = sim.pop();
                    let v4 = sim.pop();
                    sim.push(v2.clone());
                    sim.push(v1.clone());
                    sim.push(v4);
                    sim.push(v3);
                    sim.push(v2);
                    sim.push(v1);
                }
            }
            0x5f => {
                let v1 = sim.pop();
                let v2 = sim.pop();
                sim.push(v1);
                sim.push(v2);
            }
            0x60 | 0x64 | 0x68 | 0x6c | 0x70 | 0x78 | 0x7a | 0x7c | 0x7e | 0x80 | 0x82 => {
                sim.popn(2);
                sim.push(Value::Type("I".to_owned()));
            }
            0x61 | 0x65 | 0x69 | 0x6d | 0x71 | 0x79 | 0x7b | 0x7d | 0x7f | 0x81 | 0x83 => {
                sim.popn(2);
                sim.push(Value::Type("J".to_owned()));
            }
            0x62 | 0x66 | 0x6a | 0x6e | 0x72 => {
                sim.popn(2);
                sim.push(Value::Type("F".to_owned()));
            }
            0x63 | 0x67 | 0x6b | 0x6f | 0x73 => {
                sim.popn(2);
                sim.push(Value::Type("D".to_owned()));
            }
            0x74 => {
                sim.pop();
                sim.push(Value::Type("I".to_owned()));
            }
            0x75 => {
                sim.pop();
                sim.push(Value::Type("J".to_owned()));
            }
            0x76 => {
                sim.pop();
                sim.push(Value::Type("F".to_owned()));
            }
            0x77 => {
                sim.pop();
                sim.push(Value::Type("D".to_owned()));
            }
            0x85 | 0x8c => {
                sim.pop();
                sim.push(Value::Type("J".to_owned()));
            }
            0x86 | 0x89 => {
                sim.pop();
                sim.push(Value::Type("F".to_owned()));
            }
            0x87 | 0x8a | 0x8d => {
                sim.pop();
                sim.push(Value::Type("D".to_owned()));
            }
            0x88 | 0x8b | 0x8e | 0x91 | 0x92 | 0x93 => {
                sim.pop();
                sim.push(Value::Type("I".to_owned()));
            }
            0x8f => {
                sim.pop();
                sim.push(Value::Type("J".to_owned()));
            }
            0x90 => {
                sim.pop();
                sim.push(Value::Type("F".to_owned()));
            }
            0x94..=0x98 => {
                sim.popn(2);
                sim.push(Value::Type("I".to_owned()));
            }
            0x84 => {}
            0x99..=0x9e | 0xc6 | 0xc7 => {
                sim.pop();
                if let Some(target) = insn.jump_target() {
                    sim.target(target);
                }
            }
            0x9f..=0xa6 => {
                sim.popn(2);
                if let Some(target) = insn.jump_target() {
                    sim.target(target);
                }
            }
            0xa7 | 0xc8 => {
                if let Some(target) = insn.jump_target() {
                    sim.target(target);
                }
            }
            0xa8 | 0xc9 => {
                if let Some(target) = insn.jump_target() {
                    sim.target(target);
                }
                sim.push(Value::Unknown);
            }
            0xa9 => {}
            0xaa | 0xab => {
                sim.pop();
                match &insn.operand {
                    Operand::TableSwitch { default, targets } => {
                        sim.target(*default);
                        for t in targets {
                            sim.target(*t);
                        }
                    }
                    Operand::LookupSwitch { default, pairs } => {
                        sim.target(*default);
                        for (_, t) in pairs {
                            sim.target(*t);
                        }
                    }
                    _ => {}
                }
            }
            0xac..=0xb0 => {
                sim.pop();
            }
            0xb1 => {}
            0xb2 | 0xb4 => {
                if op == 0xb4 {
                    sim.pop();
                }
                let value = insn
                    .cp_index()
                    .and_then(|i| cp.member_ref(i))
                    .map(|(owner, name, d)| {
                        let field_type = type_of_descriptor(d);
                        if op == 0xb2 {
                            Value::StaticField {
                                field: format!("{owner}.{name}"),
                                field_type,
                            }
                        } else {
                            Value::Type(field_type)
                        }
                    })
                    .unwrap_or(Value::Unknown);
                sim.push(value);
            }
            0xb3 => {
                sim.pop();
            }
            0xb5 => sim.popn(2),
            0xb6..=0xba => {
                if let Some(index) = insn.cp_index() {
                    sim.invoke(offset, op, index);
                }
            }
            0xbb => {
                let value = insn
                    .cp_index()
                    .map(|i| Value::Type(class_type(cp, i)))
                    .unwrap_or(Value::Unknown);
                sim.push(value);
            }
            0xbc => {
                sim.pop();
                let element = match local {
                    Some(4) => "Z",
                    Some(5) => "C",
                    Some(6) => "F",
                    Some(7) => "D",
                    Some(8) => "B",
                    Some(9) => "S",
                    Some(10) => "I",
                    Some(11) => "J",
                    _ => "",
                };
                if element.is_empty() {
                    sim.push(Value::Unknown);
                } else {
                    sim.push(Value::Type(format!("[{element}")));
                }
            }
            0xbd => {
                sim.pop();
                let value = insn
                    .cp_index()
                    .map(|i| Value::Type(format!("[{}", class_type(cp, i))))
                    .unwrap_or(Value::Unknown);
                sim.push(value);
            }
            0xbe => {
                sim.pop();
                sim.push(Value::Type("I".to_owned()));
            }
            0xbf => {
                sim.pop();
            }
            0xc0 => {
                sim.pop();
                let value = insn
                    .cp_index()
                    .map(|i| Value::Type(class_type(cp, i)))
                    .unwrap_or(Value::Unknown);
                sim.push(value);
            }
            0xc1 => {
                sim.pop();
                sim.push(Value::Type("I".to_owned()));
            }
            0xc2 | 0xc3 => {
                sim.pop();
            }
            0xc5 => {
                if let Operand::MultiANewArray { index, dimensions } = insn.operand {
                    sim.popn(dimensions as usize);
                    let base = class_type(cp, index);
                    sim.push(Value::Type(format!("{}{base}", "[".repeat(dimensions as usize))));
                } else {
                    sim.push(Value::Unknown);
                }
            }
            _ => {}
        }
    }
    sim.invokes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_become_type_names() {
        assert_eq!(type_of_descriptor("Ljava/lang/String;"), "java/lang/String");
        assert_eq!(type_of_descriptor("I"), "I");
        assert_eq!(type_of_descriptor("[I"), "[I");
        assert_eq!(
            type_of_descriptor("[Lnet/minecraft/world/item/ItemStack;"),
            "[net/minecraft/world/item/ItemStack"
        );
        assert_eq!(type_of_descriptor("[[Z"), "[[Z");
    }

    #[test]
    fn value_accessors() {
        assert_eq!(Value::Str("x".to_owned()).type_name(), Some("java/lang/String"));
        assert_eq!(Value::Str("x".to_owned()).as_str(), Some("x"));
        assert_eq!(Value::Type("I".to_owned()).class_name(), None);
        assert_eq!(
            Value::Type("a/B".to_owned()).class_name(),
            Some("a/B")
        );
        assert_eq!(Value::Unknown.type_name(), None);
        let field = Value::StaticField {
            field: "a/B.C".to_owned(),
            field_type: "a/B".to_owned(),
        };
        assert_eq!(field.static_field(), Some("a/B.C"));
        assert_eq!(field.class_name(), Some("a/B"));
        assert!(Value::Type("J".to_owned()).wide());
        assert!(!Value::Type("I".to_owned()).wide());
    }
}
