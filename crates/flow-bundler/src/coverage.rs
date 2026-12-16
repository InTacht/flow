//! Inserts `__flowHit(line)` before block-level statements without adding
//! or removing lines, so a bundle's source map still names the original
//! TypeScript line.

use oxc::{
    allocator::Allocator,
    ast::ast::Statement,
    ast_visit::{Visit, walk},
    parser::Parser,
    span::{GetSpan, SourceType},
};

/// `source` with a hit call before each block-level statement, on that
/// statement's line. Parse failures come back unchanged: tests still run.
pub fn instrument_coverage(source: &str) -> String {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    if parsed.diagnostics.first().is_some() {
        return source.to_owned();
    }
    let mut finder = Finder {
        record: false,
        spans: Vec::new(),
    };
    finder.visit_program(&parsed.program);
    if finder.spans.is_empty() {
        return source.to_owned();
    }
    finder.spans.sort_unstable();
    finder.spans.dedup();
    let mut seen_lines = std::collections::BTreeSet::new();
    let mut inserts = Vec::new();
    for offset in finder.spans {
        let line = line_number(source, offset);
        if !seen_lines.insert(line) {
            continue;
        }
        inserts.push((offset as usize, format!("void __flowHit({line});")));
    }
    let mut out = source.to_owned();
    for (at, text) in inserts.into_iter().rev() {
        if out.is_char_boundary(at) {
            out.insert_str(at, &text);
        }
    }
    out
}

fn line_number(source: &str, offset: u32) -> u32 {
    let offset = (offset as usize).min(source.len());
    source[..offset]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count() as u32
        + 1
}

struct Finder {
    record: bool,
    spans: Vec<u32>,
}

impl<'a> Visit<'a> for Finder {
    /// Statement lists are the braced places a hit can sit: program, blocks,
    /// function bodies, switch cases. An unbraced `if`/`for` body is a
    /// single statement, so it is not prefixed.
    fn visit_statements(&mut self, stmts: &oxc::allocator::Vec<'a, Statement<'a>>) {
        let prev = self.record;
        self.record = true;
        walk::walk_statements(self, stmts);
        self.record = prev;
    }

    fn visit_statement(&mut self, stmt: &Statement<'a>) {
        let skip = matches!(
            stmt,
            Statement::ImportDeclaration(_) | Statement::EmptyStatement(_)
        );
        if self.record && !skip {
            self.spans.push(stmt.span().start);
        }
        let prev = self.record;
        self.record = false;
        walk::walk_statement(self, stmt);
        self.record = prev;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_stay_on_the_original_lines() {
        let source = "const value = 1;\nfunction used() {\n  return value;\n}\nused();\n";
        let code = instrument_coverage(source);
        assert_eq!(code.lines().count(), source.lines().count());
        assert!(code.contains("void __flowHit(1);const value = 1;"));
        assert!(code.contains("void __flowHit(3);return value;"));
        assert!(code.contains("void __flowHit(5);used();"));
    }

    #[cfg(feature = "bundle")]
    #[test]
    fn executed_lines_are_recorded() {
        let source = "const value = 1;\nfunction used() {\n  return value;\n}\nused();\n";
        let code = instrument_coverage(source);
        let hits = flow_js::LineHits::default();
        flow_js::arm_coverage(hits.clone());
        let host = flow_js::Host::new().unwrap();
        host.eval_source(&code).unwrap();
        let hits = hits.lock().unwrap();
        assert!(hits.get(&1).copied().unwrap_or(0) >= 1);
        assert!(hits.get(&3).copied().unwrap_or(0) >= 1, "{hits:?}");
        assert!(hits.get(&5).copied().unwrap_or(0) >= 1);
    }

    #[test]
    fn an_unbraced_if_keeps_its_body() {
        let source = "if (true) value = 1;\n";
        let code = instrument_coverage(source);
        assert!(code.starts_with("void __flowHit(1);if (true) value = 1;"));
        assert!(!code.contains("if (true) void"));
    }
}
