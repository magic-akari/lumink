//! Read names and expressions from the SWC AST.

use std::borrow::Cow;
use swc_next_ecma_ast::{
    Ast, AstNode, Expr, ExprData, IdentifierReference, PropertyKey, PropertyKeyData,
    Span as SourceSpan, SubRange, TsType, TsTypeData, TsTypeNameData,
};

pub(super) fn nodes<'tree, T: AstNode + 'tree>(
    ast: &'tree Ast<'_>,
    range: SubRange<T>,
) -> impl DoubleEndedIterator<Item = T> + 'tree {
    range
        .iter()
        .map(move |index| ast.get_node_in_sub_range(index))
}

pub(super) fn inner_expression(ast: &Ast<'_>, mut expression: Expr) -> Expr {
    loop {
        expression = match ast.expr_data(expression) {
            ExprData::ParenthesizedExpression(node) => node.expression(ast),
            ExprData::TsAsExpression(node)
                if const_assertion_name(ast, node.type_annotation(ast)).is_some() =>
            {
                node.expression(ast)
            }
            ExprData::TsSatisfiesExpression(node) => node.expression(ast),
            ExprData::TsInstantiationExpression(node) => node.expression(ast),
            ExprData::TsNonNullExpression(node) => node.expression(ast),
            ExprData::TsTypeAssertion(node)
                if const_assertion_name(ast, node.type_annotation(ast)).is_some() =>
            {
                node.expression(ast)
            }
            _ => return expression,
        };
    }
}

pub(super) fn unparenthesized(ast: &Ast<'_>, mut expression: Expr) -> Expr {
    while let ExprData::ParenthesizedExpression(node) = ast.expr_data(expression) {
        expression = node.expression(ast);
    }
    expression
}

pub(super) fn assignment_target_expression(
    ast: &Ast<'_>,
    target: swc_next_ecma_ast::AssignmentTarget,
) -> Option<Expr> {
    use swc_next_ecma_ast::SimpleAssignmentTargetData as Target;
    Some(
        match ast.simple_assignment_target_data(target.as_simple_assignment_target(ast)?) {
            Target::IdentifierReference(node) => Expr::IdentifierReference(node),
            Target::MemberExpression(node) => Expr::MemberExpression(node),
            Target::TsAsExpression(node) => Expr::TsAsExpression(node),
            Target::TsSatisfiesExpression(node) => Expr::TsSatisfiesExpression(node),
            Target::TsTypeAssertion(node) => Expr::TsTypeAssertion(node),
            Target::TsNonNullExpression(node) => Expr::TsNonNullExpression(node),
        },
    )
}

pub(super) fn const_assertion_name(
    ast: &Ast<'_>,
    annotation: TsType,
) -> Option<IdentifierReference> {
    let TsTypeData::TsTypeReference(reference) = ast.ts_type_data(annotation) else {
        return None;
    };
    if reference.type_arguments(ast).is_some() {
        return None;
    }
    let TsTypeNameData::IdentifierReference(identifier) =
        ast.ts_type_name_data(reference.type_name(ast))
    else {
        return None;
    };
    (ast.get_utf8(identifier.name(ast)) == "const").then_some(identifier)
}

pub(super) fn static_name<'a>(ast: &Ast<'a>, key: PropertyKey) -> Option<Cow<'a, str>> {
    match ast.property_key_data(key) {
        PropertyKeyData::IdentifierName(identifier) => {
            Some(Cow::Borrowed(ast.get_utf8(identifier.name(ast))))
        }
        PropertyKeyData::Expr(expression) => match ast.expr_data(expression) {
            ExprData::StringLiteral(string) => {
                ast.get_wtf8(string.value(ast)).as_str().map(Cow::Borrowed)
            }
            ExprData::NumericLiteral(number) => Some(Cow::Owned(number.value(ast).to_string())),
            ExprData::BigIntLiteral(number) => Some(Cow::Borrowed(ast.get_utf8(number.raw(ast)))),
            ExprData::NullLiteral(_) => Some(Cow::Borrowed("null")),
            ExprData::TemplateLiteral(template) if template.expressions(ast).is_empty() => {
                let quasi = nodes(ast, template.quasis(ast)).next()?;
                if quasi.is_cooked_undefined(ast) {
                    return None;
                }
                ast.get_wtf8(quasi.cooked(ast)).as_str().map(Cow::Borrowed)
            }
            ExprData::RegExpLiteral(regex) => {
                let pattern = ast.get_utf8(regex.pattern(ast));
                let flags = ast.get_utf8(regex.flags(ast));
                let mut name = String::with_capacity(pattern.len() + flags.len() + 2);
                name.push('/');
                name.push_str(pattern);
                name.push('/');
                for flag in ['d', 'g', 'i', 'm', 's', 'u', 'v', 'y'] {
                    if flags.contains(flag) {
                        name.push(flag);
                    }
                }
                Some(Cow::Owned(name))
            }
            _ => None,
        },
    }
}

pub(super) const fn span_key(span: SourceSpan) -> (u32, u32) {
    (span.start, span.end)
}
