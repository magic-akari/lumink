//! Project array elements and tuple positions without materializing object members.

use super::super::type_view::{ElementSource, Substitution, TupleSource, TypeView};
use super::Analysis;
use super::ast_helpers::nodes;
use super::query::{COMPOSITE_TYPE_WORK, QueryKey, TypeQuery};
use super::types::combine_result_types;
use swc_next_ecma_ast::{self as ast, TsTypeData};

impl<'ast> Analysis<'_, 'ast> {
    pub(super) fn element_source_type(
        &self,
        source: &ElementSource,
        substitution: &Substitution,
        query: &TypeQuery<'ast>,
    ) -> TypeView {
        match source {
            ElementSource::Annotation(ty) => self.type_view_from_type(*ty, substitution, query),
            ElementSource::Resolved(value) => query.clone_view(value),
            ElementSource::Literal(array, owner) => {
                let Some(_active) = query.enter(QueryKey::ArrayElement(array.node_id())) else {
                    return TypeView::Unknown;
                };
                let mut elements = Vec::new();
                for slot in array.elements(self.ast).iter() {
                    if !query.spend_units(COMPOSITE_TYPE_WORK) {
                        return TypeView::Unknown;
                    }
                    let value = match self.ast.get_node_in_sub_range(slot) {
                        Some(argument) => match self.ast.argument_data(argument) {
                            ast::ArgumentData::Expr(expression) => self
                                .expression_type_with_substitution(
                                    expression,
                                    *owner,
                                    substitution,
                                    query,
                                ),
                            ast::ArgumentData::SpreadElement(spread) => {
                                let value = self.expression_type_with_substitution(
                                    spread.argument(self.ast),
                                    *owner,
                                    substitution,
                                    query,
                                );
                                self.sequence_element(&value, query)
                                    .unwrap_or(TypeView::Unknown)
                            }
                        },
                        None => TypeView::Nullish,
                    };
                    elements.push(value);
                }
                combine_result_types(elements)
            }
        }
    }

    pub(super) fn indexed_element(
        &self,
        receiver: &TypeView,
        index: usize,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        match receiver {
            TypeView::Constrained(value) => self.indexed_element(value, index, query),
            TypeView::Array {
                element,
                substitution,
                ..
            } => Some(element.as_ref().map_or(TypeView::Unknown, |element| {
                self.element_source_type(element, substitution, query)
            })),
            TypeView::Tuple {
                source: TupleSource::Resolved(elements),
                ..
            } => elements.get(index).map(|value| query.clone_view(value)),
            TypeView::Tuple {
                source: TupleSource::Annotation(tuple),
                substitution,
                ..
            } => {
                let elements = tuple.element_types(self.ast);
                let fixed = self
                    .types
                    .tuple_prefixes
                    .get(&tuple.node_id())
                    .copied()
                    .unwrap_or(elements.len());
                if index >= fixed {
                    return None;
                }
                let element = elements.get_node(self.ast, index)?;
                let ty = match self.ast.ts_tuple_element_data(element) {
                    ast::TsTupleElementData::TsNamedTupleMember(member) => {
                        member.element_type(self.ast)
                    }
                    ast::TsTupleElementData::TsType(ty) => ty,
                };
                let ty = match self.ast.ts_type_data(ty) {
                    TsTypeData::TsOptionalType(optional) => optional.type_annotation(self.ast),
                    _ => ty,
                };
                Some(self.type_view_from_type(ty, substitution, query))
            }
            TypeView::Union(types) => {
                let mut elements = Vec::new();
                for ty in types.iter().filter(|ty| !matches!(ty, TypeView::Nullish)) {
                    if !query.spend() {
                        return None;
                    }
                    elements.push(self.indexed_element(ty, index, query)?);
                }
                Some(combine_result_types(elements))
            }
            _ => None,
        }
    }

    pub(super) fn sequence_element(
        &self,
        value: &TypeView,
        query: &TypeQuery<'ast>,
    ) -> Option<TypeView> {
        if !query.spend() {
            return None;
        }
        match value {
            TypeView::Constrained(value) => self.sequence_element(value, query),
            TypeView::Atomic(atomic) => {
                self.builtin_iteration_element(atomic.owner.as_ref()?, query)
            }
            TypeView::Array {
                element,
                substitution,
                ..
            } => Some(element.as_ref().map_or(TypeView::Unknown, |element| {
                self.element_source_type(element, substitution, query)
            })),
            TypeView::Tuple {
                source: TupleSource::Resolved(elements),
                ..
            } => Some(combine_result_types(
                elements
                    .iter()
                    .map(|value| query.clone_view(value))
                    .collect(),
            )),
            TypeView::Tuple {
                source: TupleSource::Annotation(tuple),
                ..
            } => {
                // A variadic tuple needs an element projection for its rest tail.
                if self.types.tuple_prefixes.contains_key(&tuple.node_id()) {
                    return None;
                }
                let elements = nodes(self.ast, tuple.element_types(self.ast))
                    .enumerate()
                    .map(|(index, _)| self.indexed_element(value, index, query))
                    .collect::<Option<Vec<_>>>()?;
                Some(combine_result_types(elements))
            }
            TypeView::Union(types) => {
                let elements = types
                    .iter()
                    .filter(|ty| !matches!(ty, TypeView::Nullish))
                    .map(|ty| self.sequence_element(ty, query))
                    .collect::<Option<Vec<_>>>()?;
                Some(combine_result_types(elements))
            }
            _ => None,
        }
    }
}
