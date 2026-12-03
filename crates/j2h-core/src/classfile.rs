//! Module B (part 1): a JVM class file parser.
//!
//! Reads a class file the way the JVM specification lays it out (JVMS §4):
//! the constant pool, the class and member declarations, their attributes, and
//! each method's `Code` attribute decoded into instructions. It reads bytes
//! only: no class is loaded, verified or executed.
//!
//! The parser is defensive by construction. Every read is bounds-checked and
//! every length is taken from the attribute it belongs to, so a truncated or
//! hostile class file yields an error instead of a panic or an allocation
//! driven by a declared size.

use std::collections::BTreeMap;
use std::fmt;

/// A parse failure, with the byte offset where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for ClassError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "class file offset {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for ClassError {}

fn err<T>(offset: usize, message: impl Into<String>) -> Result<T, ClassError> {
    Err(ClassError {
        offset,
        message: message.into(),
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn at(&self) -> usize {
        self.at
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn u1(&mut self) -> Result<u8, ClassError> {
        let b = *self
            .bytes
            .get(self.at)
            .ok_or_else(|| ClassError {
                offset: self.at,
                message: "unexpected end of class file".to_owned(),
            })?;
        self.at += 1;
        Ok(b)
    }

    fn u2(&mut self) -> Result<u16, ClassError> {
        Ok(u16::from_be_bytes([self.u1()?, self.u1()?]))
    }

    fn u4(&mut self) -> Result<u32, ClassError> {
        Ok(u32::from_be_bytes([self.u1()?, self.u1()?, self.u1()?, self.u1()?]))
    }

    fn i4(&mut self) -> Result<i32, ClassError> {
        Ok(self.u4()? as i32)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ClassError> {
        if self.remaining() < n {
            return err(self.at, format!("needs {n} bytes, {} left", self.remaining()));
        }
        let out = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(out)
    }

    fn skip(&mut self, n: usize) -> Result<(), ClassError> {
        self.take(n).map(|_| ())
    }
}

/// Decodes the JVM's modified UTF-8 (JVMS §4.4.7): `U+0000` is `C0 80` and a
/// supplementary character is a surrogate pair of three-byte sequences.
/// Malformed input is replaced, never rejected, and reported through the flag.
fn modified_utf8(bytes: &[u8]) -> (String, bool) {
    let mut out = String::with_capacity(bytes.len());
    let mut malformed = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let (code, len) = match b {
            0x01..=0x7f => (b as u32, 1),
            0xc0..=0xdf if i + 1 < bytes.len() => {
                (((b as u32 & 0x1f) << 6) | (bytes[i + 1] as u32 & 0x3f), 2)
            }
            0xe0..=0xef if i + 2 < bytes.len() => {
                (
                    ((b as u32 & 0x0f) << 12)
                        | ((bytes[i + 1] as u32 & 0x3f) << 6)
                        | (bytes[i + 2] as u32 & 0x3f),
                    3,
                )
            }
            0xf0..=0xf7 if i + 3 < bytes.len() => {
                (
                    ((b as u32 & 0x07) << 18)
                        | ((bytes[i + 1] as u32 & 0x3f) << 12)
                        | ((bytes[i + 2] as u32 & 0x3f) << 6)
                        | (bytes[i + 3] as u32 & 0x3f),
                    4,
                )
            }
            _ => {
                malformed = true;
                out.push('\u{fffd}');
                i += 1;
                continue;
            }
        };
        i += len;
        if (0xd800..0xdc00).contains(&code) && i + 2 < bytes.len() && bytes[i] >= 0xe0 {
            // A high surrogate followed by a low surrogate is one character.
            let low = ((bytes[i] as u32 & 0x0f) << 12)
                | ((bytes[i + 1] as u32 & 0x3f) << 6)
                | (bytes[i + 2] as u32 & 0x3f);
            if (0xdc00..0xe000).contains(&low) {
                i += 3;
                let c = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                out.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                continue;
            }
        }
        match char::from_u32(code) {
            Some(c) => out.push(c),
            None => {
                malformed = true;
                out.push('\u{fffd}');
            }
        }
    }
    (out, malformed)
}

/// One constant pool entry. `Long` and `Double` take two slots; the second is
/// [`Cp::Unused`].
#[derive(Debug, Clone, PartialEq)]
pub enum Cp {
    Unused,
    Utf8(String),
    Integer(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Class(u16),
    String(u16),
    MethodType(u16),
    Module(u16),
    Package(u16),
    Field { class: u16, nat: u16 },
    Method { class: u16, nat: u16 },
    InterfaceMethod { class: u16, nat: u16 },
    NameAndType { name: u16, desc: u16 },
    /// `CONSTANT_MethodHandle`: `kind` 1-4 is a field reference, 5-8 a method
    /// reference, 9 and 10 an interface method reference.
    MethodHandle { kind: u8, reference: u16 },
    Dynamic { bsm: u16, nat: u16 },
    InvokeDynamic { bsm: u16, nat: u16 },
}

#[derive(Debug, Clone, Default)]
pub struct ConstantPool {
    entries: Vec<Cp>,
    /// True when a `CONSTANT_Utf8` entry could not be decoded cleanly.
    pub malformed_utf8: bool,
}

impl ConstantPool {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: u16) -> Option<&Cp> {
        self.entries.get(index as usize)
    }

    pub fn utf8(&self, index: u16) -> Option<&str> {
        match self.get(index)? {
            Cp::Utf8(s) => Some(s),
            _ => None,
        }
    }

    /// The internal name of a `CONSTANT_Class` (`net/minecraft/world/item/Item`).
    pub fn class_name(&self, index: u16) -> Option<&str> {
        match self.get(index)? {
            Cp::Class(name) => self.utf8(*name),
            _ => None,
        }
    }

    /// `(name, descriptor)` of a `CONSTANT_NameAndType`.
    pub fn name_and_type(&self, index: u16) -> Option<(&str, &str)> {
        match self.get(index)? {
            Cp::NameAndType { name, desc } => Some((self.utf8(*name)?, self.utf8(*desc)?)),
            _ => None,
        }
    }

    /// `(owner, name, descriptor)` of a field or method reference.
    pub fn member_ref(&self, index: u16) -> Option<(&str, &str, &str)> {
        let (class, nat) = match self.get(index)? {
            Cp::Field { class, nat }
            | Cp::Method { class, nat }
            | Cp::InterfaceMethod { class, nat } => (*class, *nat),
            _ => return None,
        };
        let (name, desc) = self.name_and_type(nat)?;
        Some((self.class_name(class)?, name, desc))
    }

    /// The string value of a `CONSTANT_String`.
    pub fn string(&self, index: u16) -> Option<&str> {
        match self.get(index)? {
            Cp::String(s) => self.utf8(*s),
            _ => None,
        }
    }

    /// The member a `CONSTANT_MethodHandle` points at:
    /// `(owner, name, descriptor)`.
    pub fn method_handle(&self, index: u16) -> Option<(&str, &str, &str)> {
        match self.get(index)? {
            Cp::MethodHandle { reference, .. } => self.member_ref(*reference),
            _ => None,
        }
    }

    /// The descriptor of a `CONSTANT_MethodType`.
    pub fn method_type(&self, index: u16) -> Option<&str> {
        match self.get(index)? {
            Cp::MethodType(d) => self.utf8(*d),
            _ => None,
        }
    }

    /// The text of a `CONSTANT_String`, unquoted.
    pub fn string_value(&self, index: u16) -> Option<&str> {
        match self.get(index)? {
            Cp::String(s) => self.utf8(*s),
            _ => None,
        }
    }

    /// A loadable constant as text, for the analyzer's use.
    pub fn constant_text(&self, index: u16) -> Option<String> {
        match self.get(index)? {
            Cp::Integer(v) => Some(v.to_string()),
            Cp::Float(v) => Some(v.to_string()),
            Cp::Long(v) => Some(v.to_string()),
            Cp::Double(v) => Some(v.to_string()),
            Cp::String(s) => self.utf8(*s).map(|s| format!("{s:?}")),
            Cp::Class(c) => self.utf8(*c).map(|s| format!("L{s};")),
            _ => None,
        }
    }
}

fn parse_constant_pool(r: &mut Reader<'_>) -> Result<ConstantPool, ClassError> {
    let count = r.u2()? as usize;
    if count == 0 {
        return err(r.at(), "constant_pool_count is zero");
    }
    let mut entries: Vec<Cp> = Vec::with_capacity(count.min(1 << 16));
    entries.push(Cp::Unused); // index 0 is never used
    let mut malformed_utf8 = false;
    let mut i = 1;
    while i < count {
        let tag = r.u1()?;
        let entry = match tag {
            1 => {
                let len = r.u2()? as usize;
                let (s, bad) = modified_utf8(r.take(len)?);
                malformed_utf8 |= bad;
                Cp::Utf8(s)
            }
            3 => Cp::Integer(r.i4()?),
            4 => Cp::Float(f32::from_bits(r.u4()?)),
            5 => {
                let hi = r.u4()? as u64;
                let lo = r.u4()? as u64;
                Cp::Long(((hi << 32) | lo) as i64)
            }
            6 => {
                let hi = r.u4()? as u64;
                let lo = r.u4()? as u64;
                Cp::Double(f64::from_bits((hi << 32) | lo))
            }
            7 => Cp::Class(r.u2()?),
            8 => Cp::String(r.u2()?),
            9 => Cp::Field {
                class: r.u2()?,
                nat: r.u2()?,
            },
            10 => Cp::Method {
                class: r.u2()?,
                nat: r.u2()?,
            },
            11 => Cp::InterfaceMethod {
                class: r.u2()?,
                nat: r.u2()?,
            },
            12 => Cp::NameAndType {
                name: r.u2()?,
                desc: r.u2()?,
            },
            // CONSTANT_MethodHandle: a reference kind and a reference index.
            15 => Cp::MethodHandle {
                kind: r.u1()?,
                reference: r.u2()?,
            },
            // CONSTANT_MethodType: a descriptor index.
            16 => Cp::MethodType(r.u2()?),
            17 => Cp::Dynamic {
                bsm: r.u2()?,
                nat: r.u2()?,
            },
            18 => Cp::InvokeDynamic {
                bsm: r.u2()?,
                nat: r.u2()?,
            },
            19 => Cp::Module(r.u2()?),
            20 => Cp::Package(r.u2()?),
            other => return err(r.at(), format!("unknown constant pool tag {other}")),
        };
        let wide = matches!(entry, Cp::Long(_) | Cp::Double(_));
        entries.push(entry);
        i += 1;
        if wide {
            entries.push(Cp::Unused);
            i += 1;
        }
    }
    Ok(ConstantPool {
        entries,
        malformed_utf8,
    })
}

/// A value of an annotation element.
#[derive(Debug, Clone, PartialEq)]
pub enum ElementValue {
    Const(String),
    Enum { type_name: String, const_name: String },
    Class(String),
    Annotation(Box<Annotation>),
    Array(Vec<ElementValue>),
}

impl ElementValue {
    /// The string form, for an element whose value is a string or a class.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Const(s) => Some(s),
            _ => None,
        }
    }

    /// Every string in the value, recursively (class names included).
    pub fn strings(&self, out: &mut Vec<String>) {
        match self {
            Self::Const(s) => out.push(s.clone()),
            Self::Enum { const_name, .. } => out.push(const_name.clone()),
            Self::Class(c) => out.push(c.clone()),
            Self::Annotation(a) => {
                for (_, v) in &a.values {
                    v.strings(out);
                }
            }
            Self::Array(items) => {
                for v in items {
                    v.strings(out);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    /// The annotation type's descriptor, `Lorg/spongepowered/asm/mixin/Inject;`.
    pub type_desc: String,
    pub values: Vec<(String, ElementValue)>,
}

impl Annotation {
    pub fn value(&self, name: &str) -> Option<&ElementValue> {
        self.values
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }

    /// The internal name of the annotation type (`org/spongepowered/asm/mixin/Inject`).
    pub fn type_name(&self) -> &str {
        self.type_desc
            .strip_prefix('L')
            .and_then(|s| s.strip_suffix(';'))
            .unwrap_or(&self.type_desc)
    }
}

const MAX_ANNOTATION_DEPTH: u8 = 32;

fn parse_annotation(r: &mut Reader<'_>, cp: &ConstantPool, depth: u8) -> Result<Annotation, ClassError> {
    if depth > MAX_ANNOTATION_DEPTH {
        return err(r.at(), "annotation nesting is deeper than 32");
    }
    let type_desc = cp.utf8(r.u2()?).unwrap_or("").to_owned();
    let pairs = r.u2()? as usize;
    let mut values = Vec::with_capacity(pairs.min(64));
    for _ in 0..pairs {
        let name = cp.utf8(r.u2()?).unwrap_or("").to_owned();
        values.push((name, parse_element_value(r, cp, depth)?));
    }
    Ok(Annotation { type_desc, values })
}

fn parse_element_value(
    r: &mut Reader<'_>,
    cp: &ConstantPool,
    depth: u8,
) -> Result<ElementValue, ClassError> {
    let tag = r.u1()?;
    Ok(match tag {
        // A string element names a CONSTANT_Utf8 directly, and is kept as the
        // string itself, without quoting.
        b's' => {
            let index = r.u2()?;
            ElementValue::Const(cp.utf8(index).unwrap_or_default().to_owned())
        }
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' => {
            let index = r.u2()?;
            ElementValue::Const(cp.constant_text(index).unwrap_or_default())
        }
        b'e' => ElementValue::Enum {
            type_name: cp.utf8(r.u2()?).unwrap_or("").to_owned(),
            const_name: cp.utf8(r.u2()?).unwrap_or("").to_owned(),
        },
        b'c' => ElementValue::Class(cp.utf8(r.u2()?).unwrap_or("").to_owned()),
        b'@' => ElementValue::Annotation(Box::new(parse_annotation(r, cp, depth + 1)?)),
        b'[' => {
            let n = r.u2()? as usize;
            let mut items = Vec::with_capacity(n.min(256));
            for _ in 0..n {
                items.push(parse_element_value(r, cp, depth + 1)?);
            }
            ElementValue::Array(items)
        }
        other => return err(r.at(), format!("unknown element value tag {other:?}")),
    })
}

fn parse_annotations(
    r: &mut Reader<'_>,
    cp: &ConstantPool,
    end: usize,
) -> Result<Vec<Annotation>, ClassError> {
    let n = r.u2()? as usize;
    let mut out = Vec::with_capacity(n.min(64));
    for _ in 0..n {
        if r.at() >= end {
            break;
        }
        out.push(parse_annotation(r, cp, 0)?);
    }
    Ok(out)
}

fn parse_parameter_annotations(
    r: &mut Reader<'_>,
    cp: &ConstantPool,
) -> Result<Vec<Vec<Annotation>>, ClassError> {
    let params = r.u1()? as usize;
    let mut out = Vec::with_capacity(params.min(32));
    for _ in 0..params {
        let n = r.u2()? as usize;
        let mut list = Vec::with_capacity(n.min(16));
        for _ in 0..n {
            list.push(parse_annotation(r, cp, 0)?);
        }
        out.push(list);
    }
    Ok(out)
}

/// One decoded instruction.
#[derive(Debug, Clone, PartialEq)]
pub struct Insn {
    /// The byte offset in the method's code.
    pub offset: u32,
    pub opcode: u8,
    pub operand: Operand,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    None,
    Byte(i8),
    Short(i16),
    Int(i32),
    /// A branch target, as a code offset.
    Jump(u32),
    /// A constant pool index (type, field, method or constant).
    Cp(u16),
    Local(u16),
    Iinc { local: u16, delta: i16 },
    InvokeInterface { index: u16, count: u8 },
    InvokeDynamic { index: u16 },
    MultiANewArray { index: u16, dimensions: u8 },
    TableSwitch { default: u32, targets: Vec<u32> },
    LookupSwitch { default: u32, pairs: Vec<(i32, u32)> },
}

impl Insn {
    /// The constant pool index the instruction refers to, if any.
    pub fn cp_index(&self) -> Option<u16> {
        match self.operand {
            Operand::Cp(i)
            | Operand::InvokeInterface { index: i, .. }
            | Operand::InvokeDynamic { index: i }
            | Operand::MultiANewArray { index: i, .. } => Some(i),
            _ => None,
        }
    }

    /// The branch target of a conditional or unconditional jump.
    pub fn jump_target(&self) -> Option<u32> {
        match self.operand {
            Operand::Jump(t) => Some(t),
            _ => None,
        }
    }

    /// Whether control can continue at the next instruction.
    pub fn falls_through(&self) -> bool {
        !matches!(
            self.opcode,
            0xa7 | 0xaa | 0xab | 0xac | 0xad | 0xae | 0xaf | 0xb0 | 0xb1 | 0xbf
        )
    }
}

fn opcode_len(op: u8) -> usize {
    match op {
        // The variable-length ones are handled by the decoder.
        0xaa | 0xab | 0xc4 => 1,
        // 1 byte: no operand
        0x00..=0x0f
        | 0x1a..=0x35
        | 0x3b..=0x83
        | 0x85..=0x98
        | 0xac..=0xb1
        | 0xbe
        | 0xbf
        | 0xc2
        | 0xc3 => 1,
        // 2 bytes: one byte operand
        0x10 | 0x12 | 0x15..=0x19 | 0x36..=0x3a | 0xa9 | 0xbc => 2,
        // 3 bytes: two byte operand
        0x11 | 0x13 | 0x14 | 0x84 | 0x99..=0xa8 | 0xb2..=0xb8 | 0xbb | 0xbd | 0xc0 | 0xc1
        | 0xc6 | 0xc7 => 3,
        // 4 bytes
        0xc5 => 4,
        // 5 bytes
        0xb9 | 0xba | 0xc8 | 0xc9 => 5,
        _ => 1,
    }
}

/// Decodes a method's bytecode into instructions.
pub fn decode_instructions(code: &[u8]) -> Result<Vec<Insn>, ClassError> {
    let mut out = Vec::new();
    let mut pc = 0usize;
    while pc < code.len() {
        let op = code[pc];
        let at = pc;
        let operand = match op {
            0xaa => {
                // tableswitch: pad to a 4 byte boundary after the opcode.
                let pad = (4 - ((pc + 1) % 4)) % 4;
                let base = pc + 1 + pad;
                let read_i32 = |i: usize| -> Result<i32, ClassError> {
                    code.get(i..i + 4)
                        .map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                        .ok_or_else(|| ClassError {
                            offset: i,
                            message: "tableswitch runs past the code".to_owned(),
                        })
                };
                let default = (at as i64 + read_i32(base)? as i64) as u32;
                let low = read_i32(base + 4)?;
                let high = read_i32(base + 8)?;
                if high < low || (high as i64 - low as i64) > 0x1_0000 {
                    return err(at, "tableswitch has an invalid range");
                }
                let count = (high - low + 1) as usize;
                let mut targets = Vec::with_capacity(count);
                for k in 0..count {
                    targets.push((at as i64 + read_i32(base + 12 + k * 4)? as i64) as u32);
                }
                pc = base + 12 + count * 4;
                out.push(Insn {
                    offset: at as u32,
                    opcode: op,
                    operand: Operand::TableSwitch { default, targets },
                });
                continue;
            }
            0xab => {
                let pad = (4 - ((pc + 1) % 4)) % 4;
                let base = pc + 1 + pad;
                let read_i32 = |i: usize| -> Result<i32, ClassError> {
                    code.get(i..i + 4)
                        .map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                        .ok_or_else(|| ClassError {
                            offset: i,
                            message: "lookupswitch runs past the code".to_owned(),
                        })
                };
                let default = (at as i64 + read_i32(base)? as i64) as u32;
                let npairs = read_i32(base + 4)?;
                if npairs < 0 || npairs > 0x1_0000 {
                    return err(at, "lookupswitch has an invalid pair count");
                }
                let mut pairs = Vec::with_capacity(npairs as usize);
                for k in 0..npairs as usize {
                    let key = read_i32(base + 8 + k * 8)?;
                    let target = read_i32(base + 12 + k * 8)?;
                    pairs.push((key, (at as i64 + target as i64) as u32));
                }
                pc = base + 8 + npairs as usize * 8;
                out.push(Insn {
                    offset: at as u32,
                    opcode: op,
                    operand: Operand::LookupSwitch { default, pairs },
                });
                continue;
            }
            0xc4 => {
                // wide: the next opcode takes a two byte operand.
                let next = *code.get(pc + 1).ok_or_else(|| ClassError {
                    offset: pc,
                    message: "wide runs past the code".to_owned(),
                })?;
                let hi = *code.get(pc + 2).ok_or_else(|| ClassError {
                    offset: pc,
                    message: "wide runs past the code".to_owned(),
                })? as u16;
                let lo = *code.get(pc + 3).ok_or_else(|| ClassError {
                    offset: pc,
                    message: "wide runs past the code".to_owned(),
                })? as u16;
                let local = (hi << 8) | lo;
                let operand = if next == 0x84 {
                    let d_hi = *code.get(pc + 4).unwrap_or(&0) as i16;
                    let d_lo = *code.get(pc + 5).unwrap_or(&0) as i16;
                    Operand::Iinc {
                        local,
                        delta: (d_hi << 8) | d_lo,
                    }
                } else {
                    Operand::Local(local)
                };
                pc += if next == 0x84 { 6 } else { 4 };
                out.push(Insn {
                    offset: at as u32,
                    opcode: next,
                    operand,
                });
                continue;
            }
            _ => {
                let len = opcode_len(op);
                if pc + len > code.len() {
                    return err(at, "instruction runs past the code");
                }
                let bytes = &code[pc + 1..pc + len];
                match len {
                    1 => Operand::None,
                    2 => {
                        if op == 0x10 {
                            Operand::Byte(bytes[0] as i8)
                        } else if op == 0x12 {
                            Operand::Cp(bytes[0] as u16)
                        } else {
                            Operand::Local(bytes[0] as u16)
                        }
                    }
                    3 => match op {
                        0x11 => Operand::Short(i16::from_be_bytes([bytes[0], bytes[1]])),
                        0x13 | 0x14 | 0xbb | 0xbd | 0xc0 | 0xc1 | 0xb2..=0xb8 => {
                            Operand::Cp(u16::from_be_bytes([bytes[0], bytes[1]]))
                        }
                        0x84 => Operand::Iinc {
                            local: bytes[0] as u16,
                            delta: bytes[1] as i8 as i16,
                        },
                        0x99..=0xa8 | 0xc6 | 0xc7 => {
                            let delta = i16::from_be_bytes([bytes[0], bytes[1]]) as i64;
                            Operand::Jump((at as i64 + delta) as u32)
                        }
                        _ => Operand::Local(u16::from_be_bytes([bytes[0], bytes[1]])),
                    },
                    4 => Operand::MultiANewArray {
                        index: u16::from_be_bytes([bytes[0], bytes[1]]),
                        dimensions: bytes[2],
                    },
                    5 => match op {
                        0xb9 => Operand::InvokeInterface {
                            index: u16::from_be_bytes([bytes[0], bytes[1]]),
                            count: bytes[2],
                        },
                        0xba => Operand::InvokeDynamic {
                            index: u16::from_be_bytes([bytes[0], bytes[1]]),
                        },
                        0xc8 | 0xc9 => {
                            let delta =
                                i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64;
                            Operand::Jump((at as i64 + delta) as u32)
                        }
                        _ => Operand::None,
                    },
                    _ => Operand::None,
                }
            }
        };
        out.push(Insn {
            offset: at as u32,
            opcode: op,
            operand,
        });
        pc += opcode_len(op);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionHandler {
    pub start_pc: u16,
    pub end_pc: u16,
    pub handler_pc: u16,
    /// The caught type's internal name, or `None` for `finally` (`any`).
    pub catch_type: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Code {
    pub max_stack: u16,
    pub max_locals: u16,
    pub instructions: Vec<Insn>,
    pub handlers: Vec<ExceptionHandler>,
    /// `(start_pc, line_number)` pairs of the `LineNumberTable`.
    pub line_numbers: Vec<(u16, u16)>,
}

impl Code {
    /// The source line of a code offset, when the class has a line table.
    pub fn line_of(&self, offset: u32) -> Option<u16> {
        self.line_numbers
            .iter()
            .filter(|(start, _)| *start as u32 <= offset)
            .max_by_key(|(start, _)| *start)
            .map(|(_, line)| *line)
    }

    /// Edges of the control flow graph: `(from, to)` offsets. An edge to
    /// `code_len` is the method's return.
    pub fn control_flow_edges(&self, code_len: u32) -> Vec<(u32, u32)> {
        let mut edges = Vec::new();
        for (i, insn) in self.instructions.iter().enumerate() {
            let next = self
                .instructions
                .get(i + 1)
                .map(|n| n.offset)
                .unwrap_or(code_len);
            if insn.falls_through() {
                edges.push((insn.offset, next));
            }
            match &insn.operand {
                Operand::Jump(t) => edges.push((insn.offset, *t)),
                Operand::TableSwitch { default, targets } => {
                    edges.push((insn.offset, *default));
                    edges.extend(targets.iter().map(|t| (insn.offset, *t)));
                }
                Operand::LookupSwitch { default, pairs } => {
                    edges.push((insn.offset, *default));
                    edges.extend(pairs.iter().map(|(_, t)| (insn.offset, *t)));
                }
                _ => {}
            }
        }
        for h in &self.handlers {
            edges.push((h.start_pc as u32, h.handler_pc as u32));
        }
        edges
    }
}

#[derive(Debug, Clone, Default)]
pub struct Field {
    pub name: String,
    pub descriptor: String,
    pub access: u16,
    pub signature: Option<String>,
    pub annotations: Vec<Annotation>,
}

#[derive(Debug, Clone, Default)]
pub struct Method {
    pub name: String,
    pub descriptor: String,
    pub access: u16,
    pub signature: Option<String>,
    pub annotations: Vec<Annotation>,
    pub parameter_annotations: Vec<Vec<Annotation>>,
    pub exceptions: Vec<String>,
    pub code: Option<Code>,
}

impl Method {
    /// The parameter types of the descriptor: class types by their internal
    /// name, primitives and array dimensions as written.
    pub fn parameter_types(&self) -> Vec<String> {
        parse_method_descriptor(&self.descriptor).0
    }

    pub fn return_type(&self) -> String {
        parse_method_descriptor(&self.descriptor).1
    }

    pub fn is_static(&self) -> bool {
        self.access & 0x0008 != 0
    }

    pub fn is_abstract(&self) -> bool {
        self.access & 0x0400 != 0
    }

    pub fn is_native(&self) -> bool {
        self.access & 0x0100 != 0
    }

    pub fn is_synthetic(&self) -> bool {
        self.access & 0x1000 != 0
    }

    pub fn is_bridge(&self) -> bool {
        self.access & 0x0040 != 0
    }
}

/// Splits a method descriptor into its parameter types and its return type.
///
/// A class type is given by its internal name with any array dimensions kept:
/// `(Lnet/minecraft/world/level/Level;[Ljava/lang/String;)Z` gives
/// `["net/minecraft/world/level/Level", "[Ljava/lang/String;"]` and `"Z"`.
pub fn parse_method_descriptor(desc: &str) -> (Vec<String>, String) {
    let mut params = Vec::new();
    let mut ret = String::new();
    let bytes = desc.as_bytes();
    let mut i = 0;
    let mut in_params = false;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => {
                in_params = true;
                i += 1;
            }
            b')' => {
                in_params = false;
                i += 1;
            }
            _ => {
                let start = i;
                while i < bytes.len() && bytes[i] == b'[' {
                    i += 1;
                }
                let dims = &desc[start..i];
                if i >= bytes.len() {
                    break;
                }
                let ty = if bytes[i] == b'L' {
                    let end = desc[i..].find(';').map(|p| i + p).unwrap_or(bytes.len());
                    let name = format!("{dims}{}", &desc[i + 1..end]);
                    i = end + 1;
                    name
                } else {
                    let prim = format!("{dims}{}", bytes[i] as char);
                    i += 1;
                    prim
                };
                if in_params {
                    params.push(ty);
                } else {
                    ret = ty;
                }
            }
        }
    }
    (params, ret)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerClass {
    pub inner: String,
    pub outer: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapMethod {
    /// The constant pool index of the bootstrap method handle.
    pub method_ref: u16,
    pub arguments: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordComponent {
    pub name: String,
    pub descriptor: String,
    pub signature: Option<String>,
    pub annotations: Vec<Annotation>,
}

#[derive(Debug, Clone, Default)]
pub struct ClassFile {
    pub minor: u16,
    pub major: u16,
    pub access: u16,
    pub name: String,
    pub super_name: Option<String>,
    pub interfaces: Vec<String>,
    pub cp: ConstantPool,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
    pub annotations: Vec<Annotation>,
    pub signature: Option<String>,
    pub inner_classes: Vec<InnerClass>,
    pub bootstrap_methods: Vec<BootstrapMethod>,
    pub record: Vec<RecordComponent>,
    pub permitted_subclasses: Vec<String>,
    pub nest_host: Option<String>,
    pub source_file: Option<String>,
    pub deprecated: bool,
}

/// The Java release a class file's major version was introduced in.
pub fn java_release(major: u16) -> Option<u16> {
    match major {
        45 => Some(1),
        46..=u16::MAX => Some(major - 44),
        _ => None,
    }
}

impl ClassFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, ClassError> {
        let mut r = Reader::new(bytes);
        if r.u4()? != 0xCAFE_BABE {
            return err(0, "not a class file (magic is not 0xCAFEBABE)");
        }
        let minor = r.u2()?;
        let major = r.u2()?;
        let cp = parse_constant_pool(&mut r)?;
        let access = r.u2()?;
        let this_class = r.u2()?;
        let name = cp.class_name(this_class).unwrap_or("").to_owned();
        if name.is_empty() {
            return err(r.at(), "this_class does not name a class");
        }
        let super_index = r.u2()?;
        let super_name = (super_index != 0)
            .then(|| cp.class_name(super_index).map(str::to_owned))
            .flatten();
        let interface_count = r.u2()? as usize;
        let mut interfaces = Vec::with_capacity(interface_count.min(256));
        for _ in 0..interface_count {
            let index = r.u2()?;
            if let Some(n) = cp.class_name(index) {
                interfaces.push(n.to_owned());
            }
        }
        let mut class = ClassFile {
            minor,
            major,
            access,
            name,
            super_name,
            interfaces,
            cp,
            ..ClassFile::default()
        };
        class.fields = parse_members(&mut r, &class.cp, false)?
            .into_iter()
            .map(Into::into)
            .collect();
        class.methods = parse_members(&mut r, &class.cp, true)?
            .into_iter()
            .map(Into::into)
            .collect();
        // Class attributes.
        let count = r.u2()? as usize;
        for _ in 0..count {
            let (attr, len) = attribute_header(&mut r, &class.cp)?;
            let end = r.at() + len;
            match attr.as_str() {
                "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" => {
                    class
                        .annotations
                        .extend(parse_annotations(&mut r, &class.cp, end)?);
                }
                "Signature" => {
                    class.signature = class.cp.utf8(r.u2()?).map(str::to_owned);
                }
                "InnerClasses" => {
                    let n = r.u2()? as usize;
                    for _ in 0..n {
                        let inner = class.cp.class_name(r.u2()?).unwrap_or("").to_owned();
                        let outer_index = r.u2()?;
                        let outer = (outer_index != 0)
                            .then(|| class.cp.class_name(outer_index).map(str::to_owned))
                            .flatten();
                        let name_index = r.u2()?;
                        let simple = (name_index != 0)
                            .then(|| class.cp.utf8(name_index).map(str::to_owned))
                            .flatten();
                        r.skip(2)?; // inner_class_access_flags
                        class.inner_classes.push(InnerClass {
                            inner,
                            outer,
                            name: simple,
                        });
                    }
                }
                "BootstrapMethods" => {
                    let n = r.u2()? as usize;
                    for _ in 0..n {
                        let method_ref = r.u2()?;
                        let args = r.u2()? as usize;
                        let mut arguments = Vec::with_capacity(args.min(64));
                        for _ in 0..args {
                            arguments.push(r.u2()?);
                        }
                        class.bootstrap_methods.push(BootstrapMethod {
                            method_ref,
                            arguments,
                        });
                    }
                }
                "Record" => {
                    let n = r.u2()? as usize;
                    for _ in 0..n {
                        let name = class.cp.utf8(r.u2()?).unwrap_or("").to_owned();
                        let descriptor = class.cp.utf8(r.u2()?).unwrap_or("").to_owned();
                        let mut signature = None;
                        let mut annotations = Vec::new();
                        let attrs = r.u2()? as usize;
                        for _ in 0..attrs {
                            let (a, l) = attribute_header(&mut r, &class.cp)?;
                            let e = r.at() + l;
                            match a.as_str() {
                                "Signature" => {
                                    signature = class.cp.utf8(r.u2()?).map(str::to_owned)
                                }
                                "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" => {
                                    annotations.extend(parse_annotations(&mut r, &class.cp, e)?)
                                }
                                _ => {}
                            }
                            r.at = e;
                        }
                        class.record.push(RecordComponent {
                            name,
                            descriptor,
                            signature,
                            annotations,
                        });
                    }
                }
                "PermittedSubclasses" => {
                    let n = r.u2()? as usize;
                    for _ in 0..n {
                        if let Some(c) = class.cp.class_name(r.u2()?) {
                            class.permitted_subclasses.push(c.to_owned());
                        }
                    }
                }
                "NestHost" => {
                    class.nest_host = class.cp.class_name(r.u2()?).map(str::to_owned);
                }
                "SourceFile" => {
                    class.source_file = class.cp.utf8(r.u2()?).map(str::to_owned);
                }
                "Deprecated" => class.deprecated = true,
                _ => {}
            }
            // An attribute's length is authoritative: skip to its end.
            r.at = end;
        }
        Ok(class)
    }

    pub fn is_interface(&self) -> bool {
        self.access & 0x0200 != 0
    }

    pub fn is_annotation(&self) -> bool {
        self.access & 0x2000 != 0
    }

    pub fn is_enum(&self) -> bool {
        self.access & 0x4000 != 0
    }

    pub fn is_record(&self) -> bool {
        self.access & 0x0010 != 0 && !self.record.is_empty()
    }

    pub fn is_synthetic(&self) -> bool {
        self.access & 0x1000 != 0
    }

    pub fn method(&self, name: &str, descriptor: &str) -> Option<&Method> {
        self.methods
            .iter()
            .find(|m| m.name == name && m.descriptor == descriptor)
    }

    /// The annotation of a type on the class, by internal name.
    pub fn annotation(&self, type_name: &str) -> Option<&Annotation> {
        self.annotations.iter().find(|a| a.type_name() == type_name)
    }

    pub fn has_annotation(&self, type_name: &str) -> bool {
        self.annotation(type_name).is_some()
    }

    /// Every class name the constant pool refers to.
    pub fn referenced_classes(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .cp
            .entries
            .iter()
            .filter_map(|e| match e {
                Cp::Class(name) => self.cp.utf8(*name).map(str::to_owned),
                _ => None,
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

fn attribute_header(r: &mut Reader<'_>, cp: &ConstantPool) -> Result<(String, usize), ClassError> {
    let name = cp.utf8(r.u2()?).unwrap_or("").to_owned();
    let len = r.u4()? as usize;
    if len > r.remaining() {
        return err(
            r.at(),
            format!("attribute {name:?} declares {len} bytes, {} left", r.remaining()),
        );
    }
    Ok((name, len))
}

fn parse_members(
    r: &mut Reader<'_>,
    cp: &ConstantPool,
    is_method: bool,
) -> Result<Vec<Member>, ClassError> {
    let count = r.u2()? as usize;
    let mut out = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let access = r.u2()?;
        let name = cp.utf8(r.u2()?).unwrap_or("").to_owned();
        let descriptor = cp.utf8(r.u2()?).unwrap_or("").to_owned();
        let mut member = Member {
            name,
            descriptor,
            access,
            ..Member::default()
        };
        let attrs = r.u2()? as usize;
        for _ in 0..attrs {
            let (attr, len) = attribute_header(r, cp)?;
            let end = r.at() + len;
            match attr.as_str() {
                "Code" if is_method => {
                    let mut code = Code {
                        max_stack: r.u2()?,
                        max_locals: r.u2()?,
                        ..Code::default()
                    };
                    let code_len = r.u4()? as usize;
                    let bytes = r.take(code_len)?;
                    code.instructions = decode_instructions(bytes)?;
                    let handlers = r.u2()? as usize;
                    for _ in 0..handlers {
                        let start_pc = r.u2()?;
                        let end_pc = r.u2()?;
                        let handler_pc = r.u2()?;
                        let catch_index = r.u2()?;
                        code.handlers.push(ExceptionHandler {
                            start_pc,
                            end_pc,
                            handler_pc,
                            catch_type: (catch_index != 0)
                                .then(|| cp.class_name(catch_index).map(str::to_owned))
                                .flatten(),
                        });
                    }
                    let code_attrs = r.u2()? as usize;
                    for _ in 0..code_attrs {
                        let (a, l) = attribute_header(r, cp)?;
                        let e = r.at() + l;
                        if a == "LineNumberTable" {
                            let n = r.u2()? as usize;
                            for _ in 0..n {
                                code.line_numbers.push((r.u2()?, r.u2()?));
                            }
                        }
                        r.at = e;
                    }
                    member.code = Some(code);
                }
                "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" => {
                    member.annotations.extend(parse_annotations(r, cp, end)?);
                }
                "RuntimeVisibleParameterAnnotations" | "RuntimeInvisibleParameterAnnotations" => {
                    member
                        .parameter_annotations
                        .extend(parse_parameter_annotations(r, cp)?);
                }
                "Signature" => {
                    member.signature = cp.utf8(r.u2()?).map(str::to_owned);
                }
                "Exceptions" => {
                    let n = r.u2()? as usize;
                    for _ in 0..n {
                        if let Some(c) = cp.class_name(r.u2()?) {
                            member.exceptions.push(c.to_owned());
                        }
                    }
                }
                _ => {}
            }
            r.at = end;
        }
        out.push(member);
    }
    Ok(out)
}

/// A field or a method, before it is split by the caller.
#[derive(Debug, Clone, Default)]
struct Member {
    name: String,
    descriptor: String,
    access: u16,
    signature: Option<String>,
    annotations: Vec<Annotation>,
    parameter_annotations: Vec<Vec<Annotation>>,
    exceptions: Vec<String>,
    code: Option<Code>,
}

impl From<Member> for Field {
    fn from(m: Member) -> Self {
        Field {
            name: m.name,
            descriptor: m.descriptor,
            access: m.access,
            signature: m.signature,
            annotations: m.annotations,
        }
    }
}

impl From<Member> for Method {
    fn from(m: Member) -> Self {
        Method {
            name: m.name,
            descriptor: m.descriptor,
            access: m.access,
            signature: m.signature,
            annotations: m.annotations,
            parameter_annotations: m.parameter_annotations,
            exceptions: m.exceptions,
            code: m.code,
        }
    }
}

/// The constant pool entries a `Methodref` or `InterfaceMethodref` names, as a map
/// from pool index to `(owner, name, descriptor)`. Used by the analyzer to
/// resolve calls without keeping the pool.
pub fn method_refs(cp: &ConstantPool) -> BTreeMap<u16, (String, String, String)> {
    let mut out = BTreeMap::new();
    for (i, entry) in cp.entries.iter().enumerate() {
        if matches!(entry, Cp::Method { .. } | Cp::InterfaceMethod { .. }) {
            if let Some((owner, name, desc)) = cp.member_ref(i as u16) {
                out.insert(i as u16, (owner.to_owned(), name.to_owned(), desc.to_owned()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modified_utf8_decodes_jvm_forms() {
        assert_eq!(modified_utf8(b"plain").0, "plain");
        // U+0000 as C0 80.
        assert_eq!(modified_utf8(&[0xc0, 0x80]).0, "\0");
        // A supplementary character as a surrogate pair of 3 byte sequences.
        let pair = [0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80];
        assert_eq!(modified_utf8(&pair).0, "\u{1f600}");
        assert_eq!(modified_utf8(&[0xe2, 0x82, 0xac]).0, "€");
        let (s, bad) = modified_utf8(&[0xff, 0x41]);
        assert_eq!(s, "\u{fffd}A");
        assert!(bad);
    }

    #[test]
    fn descriptor_split() {
        let (params, ret) = parse_method_descriptor("(Lnet/minecraft/world/level/Level;I[Ljava/lang/String;)Z");
        assert_eq!(
            params,
            vec!["net/minecraft/world/level/Level", "I", "[java/lang/String"]
        );
        assert_eq!(ret, "Z");
        let (params, ret) = parse_method_descriptor("()V");
        assert!(params.is_empty());
        assert_eq!(ret, "V");
        let (params, ret) = parse_method_descriptor("(Lnet/neoforged/neoforge/event/tick/ServerTickEvent$Post;)V");
        assert_eq!(params, vec!["net/neoforged/neoforge/event/tick/ServerTickEvent$Post"]);
        assert_eq!(ret, "V");
    }

    #[test]
    fn opcode_lengths() {
        assert_eq!(opcode_len(0x00), 1); // nop
        assert_eq!(opcode_len(0x10), 2); // bipush
        assert_eq!(opcode_len(0x11), 3); // sipush
        assert_eq!(opcode_len(0x12), 2); // ldc
        assert_eq!(opcode_len(0x13), 3); // ldc_w
        assert_eq!(opcode_len(0x15), 2); // iload
        assert_eq!(opcode_len(0x19), 2); // aload
        assert_eq!(opcode_len(0x84), 3); // iinc
        assert_eq!(opcode_len(0x99), 3); // ifeq
        assert_eq!(opcode_len(0xa7), 3); // goto
        assert_eq!(opcode_len(0xb2), 3); // getstatic
        assert_eq!(opcode_len(0xb6), 3); // invokevirtual
        assert_eq!(opcode_len(0xb9), 5); // invokeinterface
        assert_eq!(opcode_len(0xba), 5); // invokedynamic
        assert_eq!(opcode_len(0xbb), 3); // new
        assert_eq!(opcode_len(0xc5), 4); // multianewarray
        assert_eq!(opcode_len(0xc8), 5); // goto_w
    }

    #[test]
    fn decodes_a_loop_and_a_switch() {
        // 0: iconst_0; 1: istore_1; 2: iload_1; 3: iconst_5; 4: if_icmpge 14;
        // 7: iinc 1,1; 10: goto 2; 13: return
        let code = [
            0x03, 0x3c, 0x1b, 0x08, 0xa2, 0x00, 0x0a, 0x84, 0x01, 0x01, 0xa7, 0xff,
            0xf8, 0xb1,
        ];
        let insns = decode_instructions(&code).unwrap();
        assert_eq!(insns.len(), 8);
        assert_eq!(insns[4].opcode, 0xa2);
        assert_eq!(insns[4].jump_target(), Some(14));
        assert_eq!(insns[6].jump_target(), Some(2));
        assert_eq!(
            insns[5].operand,
            Operand::Iinc {
                local: 1,
                delta: 1
            }
        );
        assert!(!insns[7].falls_through());
        let edges = Code {
            instructions: insns,
            ..Code::default()
        }
        .control_flow_edges(14);
        assert!(edges.contains(&(4, 14)));
        assert!(edges.contains(&(10, 2)));
        // A goto does not fall through.
        assert!(!edges.contains(&(10, 13)));
        // A return does not fall through to the end of the code.
        assert!(!edges.contains(&(13, 14)));

        // tableswitch with one case: default 12, low 0, high 0, target 8.
        let code = [0xaa, 0, 0, 0, 0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8];
        let insns = decode_instructions(&code).unwrap();
        assert_eq!(
            insns[0].operand,
            Operand::TableSwitch {
                default: 12,
                targets: vec![8]
            }
        );
        // lookupswitch with one pair: default 14, key 7 -> 10.
        let code = [0xab, 0, 0, 0, 0, 0, 0, 14, 0, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0, 10];
        let insns = decode_instructions(&code).unwrap();
        assert_eq!(
            insns[0].operand,
            Operand::LookupSwitch {
                default: 14,
                pairs: vec![(7, 10)]
            }
        );
        // wide iinc.
        let code = [0xc4, 0x84, 0x01, 0x00, 0xff, 0xff];
        let insns = decode_instructions(&code).unwrap();
        assert_eq!(
            insns[0].operand,
            Operand::Iinc {
                local: 256,
                delta: -1
            }
        );
    }

    #[test]
    fn truncated_code_is_an_error() {
        assert!(decode_instructions(&[0xb6, 0x00]).is_err());
        assert!(decode_instructions(&[0xaa]).is_err());
    }

    #[test]
    fn rejects_non_class() {
        assert!(ClassFile::parse(b"not a class file").is_err());
        assert!(ClassFile::parse(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 65, 0, 0]).is_err());
    }

    #[test]
    fn java_release_table() {
        assert_eq!(java_release(45), Some(1));
        assert_eq!(java_release(52), Some(8));
        assert_eq!(java_release(61), Some(17));
        assert_eq!(java_release(65), Some(21));
        assert_eq!(java_release(69), Some(25));
    }
}
