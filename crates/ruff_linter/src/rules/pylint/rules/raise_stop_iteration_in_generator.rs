use ruff_macros::{ViolationMetadata, derive_message_formats};
use ruff_python_ast::{
    self as ast,
    helpers::map_callable,
    visitor::{Visitor, walk_expr, walk_stmt},
};
use ruff_python_semantic::{ScopeId, SemanticModel};
use ruff_text_size::Ranged;

use crate::Violation;
use crate::checkers::ast::Checker;
use crate::codes::Category;

/// ## What it does
/// Checks for explicit `raise StopIteration` in generator functions.
///
/// ## Why is this bad?
/// Raising `StopIteration` in a generator function causes a `RuntimeError`
/// when the generator is iterated over.
///
/// Instead of `raise StopIteration`, use `return` in generator functions.
///
/// ## Example
/// ```python
/// def my_generator():
///     yield 1
///     yield 2
///     raise StopIteration  # This causes RuntimeError at runtime
/// ```
///
/// Use instead:
/// ```python
/// def my_generator():
///     yield 1
///     yield 2
///     return  # Use return instead
/// ```
///
/// ## References
/// - [PEP 479](https://peps.python.org/pep-0479/)
/// - [Python documentation](https://docs.python.org/3/library/exceptions.html#StopIteration)
#[derive(ViolationMetadata)]
#[violation_metadata(stable_since = "0.16.0", category = Category::Correctness)]
pub(crate) struct RaiseStopIterationInGenerator;

impl Violation for RaiseStopIterationInGenerator {
    #[derive_message_formats]
    fn message(&self) -> String {
        "Explicit `raise StopIteration` in generator".to_string()
    }

    fn fix_title(&self) -> Option<String> {
        Some("Use `return` instead".to_string())
    }
}

/// PLR1708
pub(crate) fn raise_stop_iteration_in_generator(
    checker: &Checker,
    function_def: &ast::StmtFunctionDef,
    scope_id: ScopeId,
) {
    let mut analyzer = GeneratorAnalyzer {
        checker,
        scope_id,
        has_yield: false,
        stop_iteration_raises: Vec::new(),
    };

    analyzer.visit_body(&function_def.body);

    if analyzer.has_yield {
        for raise_stmt in analyzer.stop_iteration_raises {
            checker.report_diagnostic(RaiseStopIterationInGenerator, raise_stmt.range());
        }
    }
}

struct GeneratorAnalyzer<'a, 'b> {
    checker: &'a Checker<'b>,
    scope_id: ScopeId,
    has_yield: bool,
    stop_iteration_raises: Vec<&'a ast::StmtRaise>,
}

impl<'a> Visitor<'a> for GeneratorAnalyzer<'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a ast::Stmt) {
        match stmt {
            ast::Stmt::FunctionDef(_) => {}
            ast::Stmt::Raise(raise @ ast::StmtRaise { exc: Some(exc), .. }) => {
                if is_builtin_stop_iteration(exc, self.scope_id, self.checker.semantic()) {
                    self.stop_iteration_raises.push(raise);
                }
                walk_stmt(self, stmt);
            }
            _ => walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'a ast::Expr) {
        match expr {
            ast::Expr::Lambda(_) => {}
            ast::Expr::Yield(_) | ast::Expr::YieldFrom(_) => {
                self.has_yield = true;
                walk_expr(self, expr);
            }
            _ => walk_expr(self, expr),
        }
    }
}

/// Return `true` if `exc` refers to the builtin `StopIteration` exception in the generator scope.
fn is_builtin_stop_iteration(exc: &ast::Expr, scope_id: ScopeId, semantic: &SemanticModel) -> bool {
    let Some(qualified_name) = semantic.resolve_qualified_name(map_callable(exc)) else {
        return false;
    };

    match qualified_name.segments() {
        ["", "StopIteration"] => {
            // Even if `raise StopIteration` appears before a local assignment to `StopIteration`,
            // Python treats `StopIteration` as a local variable for the entire function body
            // (raising `UnboundLocalError`/`NameError` rather than `builtins.StopIteration`).
            semantic.scopes[scope_id]
                .get("StopIteration")
                .is_none_or(|binding_id| {
                    let binding = semantic.binding(binding_id);
                    binding.kind.is_builtin() || binding.is_global() || binding.is_nonlocal()
                })
        }
        ["builtins", "StopIteration"] => true,
        _ => false,
    }
}
