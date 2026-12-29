use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rule {
    JsxTag,
    ClosingTag,
    RustPattern,
    Read,
    Write,
    Update,
    Other,
    Inherit,
    Context,
}

pub(super) type Positions = HashMap<(&'static str, &'static str), Rule>;

// A bare parent names its unfielded children. A dotted entry names one field.
// Keep the arrays static so initializing a language never puts its table on the Wasm stack.
macro_rules! roles {
    ($($role:ident => [$($parent:ident $(.$field:ident)?,)*],)*) => {{
        static TABLE: LazyLock<Positions> = LazyLock::new(|| {
            const ENTRIES: &[((&str, &str), Rule)] = &[
                $($(((stringify!($parent), stringify!($($field)?)), Rule::$role),)*)*
            ];
            let table: Positions = ENTRIES.iter().copied().collect();
            debug_assert_eq!(table.len(), ENTRIES.len());
            table
        });
        &TABLE
    }};
}

pub(super) fn parent(kind: &str) -> &str {
    match kind {
        "for_element" => "for_statement",
        _ => kind,
    }
}

// code-gauge-allow functionNcss -- One entry per grammar keeps each set of positions together for review against node-types.json.
pub(super) fn for_language(language: &str) -> &'static Positions {
    match language {
        "c" => roles! {
            Write => [
                assignment_expression.left, declaration.declarator, init_declarator.declarator,
                parameter_declaration, parameter_declaration.declarator,
            ],
            Update => [
                update_expression.argument,
            ],
            Inherit => [
                attributed_declarator,
                array_declarator, array_declarator.declarator, attributed_declarator.declarator,
                function_declarator, function_declarator.declarator, parenthesized_declarator,
                parenthesized_declarator.declarator, parenthesized_expression, pointer_declarator,
                pointer_declarator.declarator,
            ],
            Other => [
                field_declaration.declarator, function_definition, type_definition.declarator,
                attribute.name, attribute.prefix, attribute_specifier.name, enumerator.name,
                function_definition.declarator, gnu_asm_goto_list.label,
                gnu_asm_input_operand.symbol, gnu_asm_output_operand.symbol, goto_statement.label,
                header_macro_invocation.name, macro_specifier.name, macro_type_specifier.name,
                ms_declspec_modifier, platform_version.platform, preproc_arg,
                preproc_argument_group, preproc_def.name, preproc_defined, preproc_elif,
                preproc_elif.condition, preproc_elifdef, preproc_elifdef.name, preproc_else,
                preproc_function_def.name, preproc_if, preproc_if.condition, preproc_ifdef,
                preproc_ifdef.name, preproc_include.path, preproc_include_argument,
                preproc_parameter_group, preproc_params,
            ],
            Read => [
                abstract_array_declarator.size, alignas_qualifier, argument_list,
                argument_list.argument, argument_list.left, argument_list.right,
                array_declarator.size, assignment_expression.right, binary_expression.left,
                binary_expression.right, bit_int_specifier, bitfield_clause,
                call_expression.function, case_statement.end_value, case_statement.value,
                cast_expression.value, comma_expression.left, comma_expression.right,
                concatenated_string, conditional_expression.alternative,
                conditional_expression.condition, conditional_expression.consequence,
                countof_expression.value, declaration.value, enumerator.value, expression_statement,
                expression_statement.left, expression_statement.right, extension_expression,
                field_expression.argument, for_statement.condition, for_statement.initializer,
                for_statement.update, generic_expression, gnu_asm_input_operand.value,
                gnu_asm_output_operand.value, init_declarator.value, initializer_list,
                initializer_pair.value, macro_block_statement.macro, macro_type_specifier,
                parameter_list, pointer_expression.argument, return_statement,
                sizeof_expression.value, subscript_designator, subscript_expression.argument,
                subscript_expression.index, subscript_range_designator.end,
                subscript_range_designator.start, typeof_specifier, unary_expression.argument,
                va_arg_expression.value,
            ],
        },
        "cpp" => roles! {
            Write => [
                assignment_expression.left, declaration.declarator,
                explicit_object_parameter_declaration, for_range_loop.declarator,
                init_declarator.declarator, lambda_capture_initializer.left,
                optional_parameter_declaration, optional_parameter_declaration.declarator,
                parameter_declaration, parameter_declaration.declarator,
                variadic_parameter_declaration, variadic_parameter_declaration.declarator,
            ],
            Update => [
                update_expression.argument,
            ],
            Inherit => [
                preproc_elif.declarator, preproc_elifdef.declarator, preproc_else.declarator,
                preproc_if.declarator, preproc_ifdef.declarator,
                array_declarator, array_declarator.declarator, attributed_declarator,
                function_declarator, function_declarator.declarator, parenthesized_declarator,
                parenthesized_declarator.declarator, parenthesized_expression, pointer_declarator,
                pointer_declarator.declarator, reference_declarator,
                reference_declarator.declarator, structured_binding_declarator, variadic_declarator,
            ],
            Context => [
                qualified_identifier.name,
            ],
            Other => [
                field_declaration.declarator, lambda_expression.declarator, type_definition.declarator,
                attribute.name, attribute.prefix, attribute_declaration.namespace,
                attribute_specifier.name, class_member_label.name, concept_definition.name,
                destructor_name, enumerator.name, function_definition.declarator,
                gnu_asm_goto_list.label, gnu_asm_input_operand.symbol,
                gnu_asm_output_operand.symbol, goto_statement.label, macro_specifier.name,
                macro_type_specifier.name, module_name, ms_declspec_modifier, operator_name,
                optional_type_parameter_declaration.name, parameter_or_argument.name,
                platform_version.platform, preproc_def.name, preproc_defined, preproc_elif,
                preproc_elif.condition, preproc_elif.right, preproc_elifdef, preproc_elifdef.name,
                preproc_elifdef.right, preproc_else, preproc_else.right, preproc_function_def.name,
                preproc_if, preproc_if.condition, preproc_if.right, preproc_ifdef,
                preproc_ifdef.name, preproc_ifdef.right, preproc_include.path,
                preproc_include_argument, preproc_params, template_function.name, template_id.name,
                template_template_parameter_declaration, type_parameter_declaration,
                using_declaration, variadic_type_parameter_declaration,
            ],
            Read => [
                abstract_array_declarator.size, alignas_qualifier, ambiguous_declarator.declarator,
                ambiguous_macro_declaration, ambiguous_macro_declaration.declarator,
                ambiguous_macro_declaration.value, annotation, argument_list, array_declarator.size,
                assignment_expression.right, attribute_specifier.function, binary_expression.left,
                binary_expression.right, bit_int_specifier, bitfield_clause, bracketed_operands,
                call_expression.function, case_statement.end_value, case_statement.value,
                cast_expression.value, class_specifier, co_await_expression.argument,
                co_return_statement, co_yield_expression.operand, comma_expression.left,
                comma_expression.right, compound_requirement, concatenated_string,
                concept_definition, condition_clause.value, conditional_expression.alternative,
                conditional_expression.condition, conditional_expression.consequence,
                constraint_conjunction.left, constraint_conjunction.right,
                constraint_disjunction.left, constraint_disjunction.right, declaration.value,
                decltype, delete_expression, else_clause, enumerator.value,
                expansion_statement.declarator, expansion_statement.right,
                explicit_function_specifier, expression_statement, extension_expression,
                field_declaration.default_value, field_expression.argument, fold_expression.left,
                fold_expression.right, for_range_loop.body, for_range_loop.right,
                for_statement.body, for_statement.condition, for_statement.initializer,
                for_statement.update, generic_expression, gnu_asm_input_operand.value,
                gnu_asm_output_operand.value, if_statement.consequence, init_declarator.value,
                initializer_list, initializer_pair.value, lambda_capture_initializer.right,
                lambda_capture_specifier, macro_argument_tokens, named_cast_expression.value,
                nested_requirement.constraint, new_declarator.length, noexcept, offsetof_expression,
                operator_operand.left, operator_operand.right,
                optional_parameter_declaration.default_value, pack_index_expression.index,
                pack_index_expression.pack, pack_index_specifier.index, parameter_list,
                parameter_or_argument.value, parameter_or_argument_list,
                parameter_pack_expansion.pattern, parenthesized_operands,
                pointer_expression.argument, postfix_operand.operand, reflect_expression,
                requires_clause.constraint, return_statement, simple_requirement,
                sizeof_expression.value, static_assert_declaration.condition, struct_specifier,
                subscript_argument_list, subscript_designator, subscript_expression.argument,
                subscript_range_designator.end, subscript_range_designator.start,
                template_argument_list, template_instantiation.declarator, throw_expression,
                throw_statement, typeid_expression.value, typeof_specifier,
                unary_expression.argument, union_specifier, va_arg_expression.value,
            ],
        },
        "csharp" => roles! {
            Context => [join_clause, join_into_clause, let_clause, query_expression,],
            Write => [
                variable_declaration,
                bracketed_parameter_list, is_pattern_expression.pattern, parameter_list,
                assignment_expression.left, catch_declaration.name, declaration_expression.name,
                declaration_pattern.name, foreach_statement.left, from_clause.name,
                lambda_expression.parameters, list_pattern.name, parameter, parameter.name,
                parenthesized_variable_designation.name, receiver_parameter,
                receiver_parameter.name, recursive_pattern.name, tuple_pattern.name,
                variable_declarator.name,
            ],
            Inherit => [
                and_pattern.left, and_pattern.right, argument, tuple_expression,
                negated_pattern, or_pattern.left,
                or_pattern.right, parenthesized_pattern, recursive_pattern,
                list_pattern, parenthesized_expression, slice_pattern, tuple_pattern,
            ],
            Other => [
                accessor_declaration.name, alias_qualified_name.alias, alias_qualified_name.name,
                argument.name, array_type.type, as_expression.right, attribute.name,
                attribute_argument.name, attribute_target_specifier, base_list,
                break_statement.label, calling_convention, cast_expression.type,
                catch_declaration.type, class_declaration.name, constructor_declaration.name,
                continue_statement.label, conversion_operator_declaration.type,
                declaration_expression.type, declaration_pattern.type, default_expression.type,
                delegate_declaration.name, delegate_declaration.returns,
                destructor_declaration.name, enum_header, enum_member_declaration.name,
                event_declaration.name, event_declaration.type, explicit_interface_specifier,
                extern_alias_directive.name, file_scoped_namespace_declaration.name,
                foreach_statement.type, from_clause.type, function_pointer_parameter.type,
                generic_name, indexer_declaration.type, interface_declaration.name,
                invalid_expression, join_clause.type, lambda_expression.type,
                local_function_statement.name, local_function_statement.returns,
                member_access_expression.name, member_binding_expression.name,
                method_declaration.name, method_declaration.returns, namespace_declaration.name,
                nullable_type.type, object_creation_expression.type, operator_declaration.type,
                parameter.type, pointer_type.type, preproc_define, preproc_if.condition,
                preproc_pragma, preproc_undef, property_declaration.name, property_declaration.type,
                qualified_name.name, qualified_name.qualifier, receiver_parameter.type,
                record_declaration.name, recursive_pattern.type, ref_type.type,
                refvalue_expression.type, scoped_type.type, sizeof_expression.type,
                struct_declaration.name, tuple_element.name, tuple_element.type, type_argument_list,
                type_parameter, type_parameter.name, type_parameter_constraint.type,
                type_parameter_constraints_clause, type_pattern.type, typeof_expression.type,
                union_case_list, union_declaration.name, using_directive, using_directive.name,
                variable_declaration.type,
            ],
            Read => [
                switch_section,
                anonymous_object_creation_expression, array_rank_specifier,
                arrow_expression_clause, as_expression.left, assignment_expression.right,
                attribute_argument, await_expression, binary_expression.left,
                binary_expression.right, cast_expression.value, catch_filter_clause,
                checked_expression, conditional_access_expression.condition,
                conditional_expression.alternative, conditional_expression.condition,
                conditional_expression.consequence, constant_pattern, do_statement.condition,
                element_access_expression.expression, enum_member_declaration.value,
                expression_element, for_statement.condition, for_statement.initializer,
                for_statement.update, foreach_statement.right, from_clause, goto_statement,
                group_clause, if_statement.condition, indexer_declaration.value,
                initializer_expression, interpolation, interpolation_alignment_clause,
                invocation_expression.function, is_pattern_expression.expression,
                labeled_statement, lambda_expression.body,
                lock_statement, makeref_expression, member_access_expression.expression,
                order_by_clause, postfix_unary_expression, prefix_unary_expression,
                property_declaration.value, range_expression, ref_expression,
                reftype_expression, refvalue_expression.value, relational_pattern, return_statement,
                select_clause, spread_element, subpattern, switch_expression, switch_expression_arm,
                switch_statement.value, throw_expression, throw_statement,
                unary_expression.argument, unsafe_expression, using_statement, variable_declarator,
                when_clause, where_clause, while_statement.condition, with_expression,
                with_initializer, yield_statement,
            ],
        },
        "dart" => roles! {
            Write => [
                assignment_expression.left, catch_clause.exception, catch_clause.stack_trace,
                for_statement.name, formal_parameter, formal_parameter.name,
                initialized_identifier.name, initialized_variable_definition.name,
                optional_formal_parameters, super_formal_parameter, variable_pattern.name,
            ],
            Inherit => [
                cast_pattern, for_statement, list_literal, list_pattern, null_assert_pattern,
                null_check_pattern, object_pattern, parenthesized_expression, record_pattern,
                rest_pattern,
            ],
            Context => [
                pattern_assignment, pattern_variable_declaration,
            ],
            Other => [
                annotation, annotation.name, break_statement, cascade_call_expression.property,
                cascade_member_expression.property, cascade_null_aware_member_expression.property,
                class_declaration.name, combinator, const_object_expression.constructor,
                constant_constructor_signature.name, constructor_signature.name, continue_statement,
                dotted_identifier_list, enum_constant.name, enum_declaration.name,
                extension_declaration.name, extension_type_declaration.name,
                factory_constructor_signature.name, field_initializer.name, function_signature.name,
                getter_signature.name, label, member_expression.property, mixin_declaration.name,
                new_expression.constructor, null_aware_member_expression.property,
                primary_constructor.name, qualified, record_type_field.name,
                redirecting_factory_constructor_signature.name, setter_signature.name,
                static_member_shorthand, symbol_literal, type_parameter, type_parameter.name,
                type_parameters, typed_identifier.name,
            ],
            Read => [
                arguments, assertion, assignment_expression.right, await_expression,
                binary_expression, call_expression.function, cascade_index_expression.index,
                cascade_null_aware_index_expression.index, cascade_section, cascade_selector,
                conditional_expression, conditional_expression.alternative,
                conditional_expression.consequence, constant_pattern, constructor_param,
                enum_constant, expression_statement, field_initializer.value,
                for_statement.body, for_statement.condition, for_statement.init, for_statement.update,
                for_statement.value, function_body, function_expression_body, if_case_clause,
                if_element.alternative, if_element.condition, if_element.consequence,
                if_statement.condition, index_expression.index, index_expression.object,
                initialized_identifier.value, initialized_variable_definition.value,
                initializer_list_entry, instantiation_expression.function, labeled_statement,
                library_import.alias, map_pattern, member_expression.object,
                mixin_application_class, named_argument, null_assertion_expression.value,
                null_aware_element, null_aware_index_expression.index,
                null_aware_index_expression.object, null_aware_member_expression.object,
                null_aware_pair.key, null_aware_pair.value, pair.key, pair.value,
                postfix_expression.argument, record_literal,
                redirecting_factory_constructor_signature.target_constructor, return_statement,
                set_or_map_literal, spread_element.value, switch_expression_case,
                switch_statement_case, template_substitution, throw_expression.value,
                type_cast_expression, type_test_expression, unary_expression, yield_each_statement,
                yield_statement,
            ],
        },
        "go" => roles! {
            Write => [
                assignment_statement.left, const_spec.name, parameter_declaration.name,
                range_clause.left, short_var_declaration.left, type_switch_statement.alias,
                var_spec.name, variadic_parameter_declaration.name,
            ],
            Inherit => [
                composite_literal.body, expression_list, keyed_element.key,
                parenthesized_expression,
            ],
            Context => [
                literal_element, literal_value,
            ],
            Other => [
                composite_literal.type, function_declaration.name, invalid_expression,
                type_parameter_declaration.name,
            ],
            Read => [
                assignment_statement.right, const_spec.value, expression_case.value,
                return_statement, short_var_declaration.right, var_spec.value,
                argument_list, array_type.length, binary_expression.left, binary_expression.right,
                call_expression.function, dec_statement, defer_statement, expression_statement,
                expression_switch_statement.value, for_clause.condition, for_statement,
                go_statement, if_statement.condition, inc_statement, index_expression.index,
                index_expression.operand, range_clause.right, selector_expression.operand,
                send_statement.channel, send_statement.value, slice_expression.capacity,
                slice_expression.end, slice_expression.operand, slice_expression.start,
                type_assertion_expression.operand, type_switch_statement.value,
                unary_expression.operand, variadic_argument,
            ],
        },
        "haskell" => roles! {
            Write => [
                alternative.pattern, bind.name, bind.pattern, field_pattern.pattern, generator.pattern,
                implicit_parameter.name, pattern_guard.pattern, patterns,
            ],
            Inherit => [
                apply.argument, apply.function, as.bind, as.pattern, field_name,
                field_pattern.field, field_update.field, infix_chain.operand,
                irrefutable.pattern, list.element, or_pattern.alternative, parens.pattern,
                record.field, signature.pattern, strict.pattern, tuple.element, unboxed_sum.element,
                view_pattern.pattern,
            ],
            Other => [
                field.name, field_path.field, field_path.subfield, projection.field, quote,
                annotated.kind, apply.constructor, bind.type, binding_list.name, children.element,
                constructor_synonym.name, constructor_synonym.type, context.context, context.type,
                data_family.kind, data_type.head, data_type.kind, default_types.type,
                deriving.classes, deriving_instance.head, equation, equation.head,
                explicit_type.type, export.variable, field, field.type, forall.type, function.name,
                function.parameter, function.result, implicit_parameter.type, instance.head,
                kind_application.type, kind_signature.kind, lazy_field.type, modifier, newtype.head,
                newtype.kind, parens.type, prefix.field, prefix.type, projection_selector.field,
                qualified.id, quoted_type, quoter, record.constructor, record.type, signature.kind,
                signature.name, signature.type, strict_field.type, th_quoted_name.name,
                th_quoted_name.type, type_application.type, type_binder.type, type_family.kind,
                type_family_result.result, type_instance, type_instance.head, type_synonym.type,
                unboxed_sum.type, via.type,
            ],
            Read => [
                annotated.bind, arithmetic_sequence.from, arithmetic_sequence.step,
                arithmetic_sequence.to, arrow_form.expression, bind.expression, boolean, case,
                conditional.else, conditional.if, conditional.then, constructor_synonym.pattern,
                equation.pattern, equation.synonym, exp, field_update.expression, fundep.determined,
                fundep.matched, generator.expression, group.classifier, group.key,
                import_name.variable, inferred.bind, infix.bind, infix.left_operand,
                infix.right_operand, infix_id, invisible.bind, lambda.expression,
                left_section.left_operand, let_in.expression, list_comprehension.expression,
                match.expression, namespaced_child.variable, operator_chain.operand, parens.bind,
                parens.expression, pattern_guard.expression, proc.command, proc.pattern,
                projection.expression, quantified_variables.bind, quoted_expression, quoted_pattern,
                record.expression, right_section.right_operand, signature.expression,
                splice.expression, top_splice, transform.key, transform.transformation,
                type_family_injectivity.determined, type_family_injectivity.result,
                type_params.bind, view_pattern.expression,
            ],
        },
        "java" => roles! {
            Write => [
                field_declaration.declarator, local_variable_declaration.declarator,
                instanceof_expression.pattern, pattern, record_pattern_body,
                assignment_expression.left, catch_formal_parameter, catch_formal_parameter.name,
                enhanced_for_statement.name, formal_parameter, formal_parameter.name,
                formal_parameters, inferred_parameters, instanceof_expression.name,
                lambda_expression.parameters, receiver_parameter, resource.name,
                spread_parameter.name, type_pattern, variable_declarator.name,
            ],
            Inherit => [
                parenthesized_expression, record_pattern,
            ],
            Context => [
                method_reference,
            ],
            Other => [
                annotation.name, annotation_type_declaration.name, class_declaration.name,
                compact_constructor_declaration.name, constructor_declaration.name,
                enum_constant.name, enum_declaration.name, field_access.field, import_declaration,
                interface_declaration.name, method_declaration.name, method_invocation.name,
                module_declaration.name, module_directive.name, package_declaration,
                record_declaration.name, scoped_identifier.name, type_parameter, type_parameters,
            ],
            Read => [
                annotation_argument_list, argument_list, array_access.array, array_access.index,
                array_initializer, assert_statement, assignment_expression.right,
                binary_expression.left, binary_expression.right, break_statement,
                cast_expression.value, constructor_declaration.value, continue_statement,
                dimensions_expr.index, element_value_pair.key, element_value_pair.value,
                enhanced_for_statement.value, explicit_constructor_invocation.object,
                expression_statement, field_access.object, for_statement.condition,
                for_statement.init, for_statement.update, guard, instanceof_expression.left,
                labeled_statement, lambda_expression.body, method_declaration.value,
                method_invocation.object, module_directive.targets, object_creation_expression,
                resource, resource.value, return_statement, scoped_identifier.scope, switch_label,
                ternary_expression.alternative, ternary_expression.condition,
                ternary_expression.consequence, throw_statement, unary_expression.operand,
                update_expression, variable_declarator.value, yield_statement,
            ],
        },
        "javascript" => roles! {
            JsxTag => [jsx_opening_element.name, jsx_self_closing_element.name,],
            ClosingTag => [jsx_closing_element.name,],
            Write => [
                lexical_declaration, using_declaration, variable_declaration,
                arrow_function.parameter, assignment_expression.left, assignment_pattern.left,
                catch_clause.parameter, for_in_clause.left, formal_parameters, import_clause,
                import_specifier.alias, namespace_import, object_assignment_pattern.left,
                variable_declarator.name,
            ],
            Update => [
                augmented_assignment_expression.left, update_expression.argument,
            ],
            Inherit => [
                array_pattern, object_pattern, pair_pattern.value, parenthesized_expression,
                rest_pattern,
            ],
            Other => [
                class.name, class_declaration.name, export_specifier.name,
                function_declaration.name, function_expression.name, generator_function.name,
                generator_function_declaration.name, import_specifier.name,
                jsx_namespace_name, namespace_export,
            ],
            Read => [
                arguments, array, arrow_function.body, assignment_expression.right,
                assignment_pattern.right, augmented_assignment_expression.right, await_expression,
                binary_expression.left, binary_expression.right, call_expression.function,
                class_heritage, computed_property_name, decorator, export_specifier.alias,
                export_statement.value, expression_statement, field_definition.value,
                for_clause.condition, for_clause.increment, for_clause.initializer,
                for_in_clause.right, jsx_expression, member_expression.object,
                new_expression.constructor, object, object_assignment_pattern.right, pair.value,
                return_statement, sequence_expression, spread_element, subscript_expression.index,
                subscript_expression.object, switch_case.value, template_substitution,
                ternary_expression.alternative, ternary_expression.condition,
                ternary_expression.consequence, throw_statement, unary_expression.argument,
                variable_declarator.value, yield_expression,
            ],
        },
        "kotlin" => roles! {
            Write => [
                assignment.left, class_parameter, class_parameters, function_value_parameters,
                lambda_parameters, parameter, setter,
            ],
            Inherit => [
                parenthesized_expression,
            ],
            Context => [
                catch_block, navigation_expression, value_argument, variable_declaration,
            ],
            Other => [
                break_expression.label, class_declaration.name, companion_object.name,
                context_parameters, continue_expression.label, function_declaration.name,
                function_type_parameters, import, object_declaration.name, qualified_identifier,
                return_expression.label, super_expression, this_expression, type_alias.type,
                type_constraint, type_parameter, type_parameters, user_type,
            ],
            Read => [
                annotated_expression, as_expression.left, assignment.right, backing_field,
                binary_expression.left, binary_expression.right, block, call_expression,
                callable_reference, collection_literal, destructuring_declaration,
                do_while_statement.body, do_while_statement.condition, enum_entry,
                explicit_delegation, for_statement, for_statement.body, function_body,
                if_expression.alternative, if_expression.condition, if_expression.consequence,
                in_expression.left, in_expression.right, index_expression, infix_expression,
                interpolation, is_expression.left, labeled_expression, lambda_literal,
                property_declaration, property_delegate, range_expression, range_test,
                return_expression, source_file, spread_expression, throw_expression,
                unary_expression.argument, when_entry.body, when_entry.condition, when_entry.guard,
                when_subject, while_statement.body, while_statement.condition,
            ],
        },
        "php" => roles! {
            Write => [
                assignment_expression.left, catch_clause.name, formal_parameters,
                property_promotion_parameter, property_promotion_parameter.name,
                reference_assignment_expression.left, simple_parameter.name,
                static_variable_declaration.name, variadic_parameter.name,
            ],
            Update => [
                augmented_assignment_expression.left, update_expression.argument,
            ],
            Inherit => [
                by_ref, list_literal, pair, parenthesized_expression,
            ],
            Context => [
                foreach_statement,
            ],
            Other => [
                member_access_expression.name, member_call_expression.name,
                nullsafe_member_access_expression.name, nullsafe_member_call_expression.name,
                property_element.name, scoped_call_expression.name,
                scoped_property_access_expression.name,
            ],
            Read => [
                anonymous_function_use_clause, argument, array_element_initializer,
                arrow_function.body, assignment_expression.right,
                augmented_assignment_expression.right, binary_expression.left,
                binary_expression.right, break_statement, case_statement.value,
                cast_expression.value, class_constant_access_expression,
                class_constant_access_expression.name_expression, clone_expression,
                conditional_expression.alternative, conditional_expression.body,
                conditional_expression.condition, const_element, continue_statement,
                declare_directive.value, dynamic_variable_name, echo_statement, encapsed_string,
                enum_case.value, error_suppression_expression, expression_statement,
                for_statement.condition, for_statement.initialize, for_statement.update,
                function_call_expression.function, global_declaration, heredoc_body,
                include_expression, include_once_expression, match_condition_list,
                match_conditional_expression.return_expression,
                match_default_expression.return_expression, member_access_expression.object,
                member_call_expression.object, nullsafe_member_access_expression.object,
                nullsafe_member_call_expression.object, object_creation_expression, print_intrinsic,
                property_element.default_value, property_hook.body,
                property_promotion_parameter.default_value, reference_assignment_expression.right,
                require_expression, require_once_expression, return_statement,
                scoped_call_expression.scope, scoped_property_access_expression.scope,
                sequence_expression, shell_command_expression, simple_parameter.default_value,
                static_variable_declaration.value, subscript_expression, throw_expression,
                unary_op_expression.argument, unset_statement, variadic_unpacking, void_cast.value,
                yield_expression,
            ],
        },
        "python" => roles! {
            Write => [
                case_clause, dict_pattern.value, keyword_pattern.value,
                aliased_import.alias, as_pattern.alias, assignment.left, case_pattern,
                default_parameter.name, except_clause.alias, for_in_clause.left, for_statement.left,
                lambda_parameters, named_expression.name, parameters, splat_pattern,
                typed_default_parameter.name, typed_parameter.name, with_item.target,
            ],
            Update => [
                augmented_assignment.left,
            ],
            Inherit => [
                as_pattern, dict_pattern, parenthesized_pattern, union_pattern,
                dictionary_splat_pattern, dotted_name, expression_list, list, list_pattern,
                list_splat_pattern, parenthesized_expression, tuple, tuple_pattern,
            ],
            Other => [
                aliased_import.name, import_from_statement.module_name, import_from_statement.name,
                import_statement.name, relative_import,
                attribute.attribute, class_definition.name, function_definition.name,
                global_statement, keyword_argument.name, keyword_pattern.name, nonlocal_statement,
                type, type_alias_statement.name, type_parameter.name, type_parameters,
            ],
            Read => [
                class_pattern, dict_pattern.key,
                argument_list, assert_statement, assignment.right, attribute.object,
                augmented_assignment.right, await, binary_operator.left, binary_operator.right,
                boolean_operator.left, boolean_operator.right, call.function,
                comparison_operator.operands, conditional_expression, decorator,
                default_parameter.value, delete_statement, dictionary_splat, elif_clause.condition,
                except_clause.value, expression_statement, for_in_clause.right, for_statement.right,
                format_expression.expression, generator_expression.body, if_clause,
                if_statement.condition, interpolation.expression, keyword_argument.value,
                lambda.body, list_comprehension.body, list_splat, match_statement.subject,
                named_expression.value, not_operator.argument, pair.key, pair.value,
                raise_statement, raise_statement.cause, return_statement, set,
                set_comprehension.body, slice, subscript.subscript, subscript.value,
                typed_default_parameter.value, unary_operator.argument, while_statement.condition,
                with_item.value, yield,
            ],
        },
        "ruby" => roles! {
            Write => [
                rescue.variable,
                as_pattern.name, assignment.left, block_parameter.name, block_parameters,
                block_parameters.locals, destructured_left_assignment, destructured_parameter,
                exception_variable, for.pattern, hash_splat_parameter.name, in_clause.pattern,
                keyword_parameter.name, lambda_parameters, lambda_parameters.locals,
                match_pattern.pattern, method_parameters, optional_parameter.name, rest_assignment,
                splat_parameter.name, test_pattern.pattern,
            ],
            Update => [
                operator_assignment.left,
            ],
            Inherit => [
                hash_pattern,
                alternative_pattern.alternatives, array_pattern, find_pattern, left_assignment_list,
                parenthesized_pattern,
            ],
            Context => [
                call.method, call.receiver,
            ],
            Other => [
                alias.alias, alias.name, invalid_expression, method.name, setter.name,
                singleton_method.name, undef, variable_reference_pattern.name,
            ],
            Read => [
                when.pattern,
                argument_list, array, as_pattern.value, assignment.right, begin, begin_block,
                binary.left, binary.right, block_argument, block_body, body_statement, case.value,
                case_match.value, conditional.alternative, conditional.condition,
                conditional.consequence, do, element_reference, element_reference.object, else,
                elsif.condition, end_block, ensure, exceptions, expression_reference_pattern.value,
                hash_splat_argument, if.condition, if_guard.condition, if_modifier.body,
                if_modifier.condition, in, interpolation, keyword_parameter.value,
                keyword_pattern.value, match_pattern.value, method.body, operator_assignment.right,
                optional_parameter.value, pair.key, pair.value, parenthesized_statements, pattern,
                program, range.begin, range.end, rescue_modifier.body, rescue_modifier.handler,
                right_assignment_list, scope_resolution.scope, singleton_class.value,
                singleton_method.body, singleton_method.object, splat_argument, superclass,
                test_pattern.value, then, unary.operand, unless.condition, unless_guard.condition,
                unless_modifier.body, unless_modifier.condition, until.condition,
                until_modifier.body, until_modifier.condition, while.condition, while_modifier.body,
                while_modifier.condition,
            ],
        },
        "rust" => roles! {
            RustPattern => [let_condition.pattern, match_arm.pattern,],
            Write => [
                assignment_expression.left, closure_parameters, const_item.name,
                for_expression.pattern, let_declaration.pattern,
                parameter, parameter.pattern, parameters, self_parameter,
                static_item.name, variadic_parameter, variadic_parameter.pattern,
            ],
            Update => [
                compound_assignment_expr.left,
            ],
            Inherit => [
                box_pattern.pattern, captured_pattern, field_pattern.name, field_pattern.pattern,
                match_pattern, mut_pattern, or_pattern, parenthesized_expression, ref_pattern,
                reference_pattern, slice_pattern, struct_pattern, tuple_pattern,
                tuple_struct_pattern,
            ],
            Other => [
                decl_macro.parameters, macro_rule.arguments, macro_rule.left, type_arguments,
                attribute, const_parameter.name, decl_macro.name, enum_variant.name,
                extern_crate_declaration.name, function_item.name, function_signature_item.name,
                label, lifetime, lifetime_parameter.name, macro_definition.name,
                macro_invocation.macro, mod_item.name, repetition_separator, scoped_identifier.name,
                scoped_identifier.path, scoped_type_identifier.path, scoped_use_list.path,
                token_repetition_pattern, token_tree_pattern, tuple_struct_pattern.type,
                type_parameter.name, type_parameters, use_as_clause.path, use_declaration.argument,
                use_list, use_wildcard.path, visibility_modifier,
            ],
            Read => [
                field_initializer_list,
                arguments, array_expression, array_expression.length, array_type.length,
                assignment_expression.right, attribute.value, attributed_expression.value,
                await_expression, base_field_initializer, become_expression, binary_expression.left,
                binary_expression.right, block, break_expression, call_expression.function,
                closure_expression.body, compound_assignment_expr.right, const_item.value,
                const_parameter.value, else_clause.condition, enum_variant.value,
                expression_statement, extern_crate_declaration.alias, field_expression.value,
                field_initializer.value, for_expression.value, generic_function.function,
                generic_pattern, if_expression.condition, index_expression, let_chain,
                let_condition.value, let_declaration.value, match_arm.value, match_expression.value,
                match_pattern.condition, range_expression, range_pattern.left, range_pattern.right,
                reference_expression.value, return_expression, shorthand_field_initializer,
                static_item.value, token_repetition, token_tree, try_expression, tuple_expression,
                type_cast_expression.value, unary_expression, use_as_clause.alias,
                while_expression.condition, yield_expression,
            ],
        },
        "tsx" => roles! {
            JsxTag => [jsx_opening_element.name, jsx_self_closing_element.name,],
            ClosingTag => [jsx_closing_element.name,],
            Write => [
                lexical_declaration, using_declaration, variable_declaration,
                arrow_function.parameter, assignment_expression.left, assignment_pattern.left,
                catch_clause.parameter, for_in_statement.left, formal_parameters, import_clause,
                import_specifier.alias, namespace_import, object_assignment_pattern.left,
                optional_parameter, optional_parameter.name, optional_parameter.pattern,
                required_parameter, required_parameter.name, required_parameter.pattern,
                variable_declarator.name,
            ],
            Update => [
                augmented_assignment_expression.left, update_expression.argument,
            ],
            Inherit => [
                array_pattern, object_pattern, pair_pattern.value, parenthesized_expression,
                rest_pattern,
            ],
            Other => [
                enum_declaration.name, export_specifier.name, function_declaration.name,
                function_expression.name, function_signature.name, generator_function.name,
                generator_function_declaration.name, import_specifier.name, index_signature.name,
                internal_module.name, jsx_namespace_name,
                module.name,
                namespace_export, nested_type_identifier.module, type_parameter.name,
                type_parameters, type_predicate.name,
            ],
            Read => [
                arguments, array, arrow_function.body, as_expression, asserts,
                assignment_expression.right, assignment_pattern.right,
                augmented_assignment_expression.right, await_expression, binary_expression.left,
                binary_expression.right, call_expression.function, computed_property_name,
                decorator, enum_assignment.value, export_specifier.alias, export_statement,
                export_statement.value, expression_statement, extends_clause.value,
                field_definition.value, for_in_statement.right, for_statement.condition,
                for_statement.increment, for_statement.initializer, import_alias,
                import_require_clause, instantiation_expression, jsx_expression,
                member_expression.object, nested_identifier.object, new_expression.constructor,
                non_null_expression, object, object_assignment_pattern.right,
                optional_parameter.value, pair.value, required_parameter.value, return_statement,
                satisfies_expression, sequence_expression, spread_element,
                subscript_expression.index, subscript_expression.object, switch_case.value,
                template_substitution, ternary_expression.alternative, ternary_expression.condition,
                ternary_expression.consequence, throw_statement, type_query,
                unary_expression.argument, variable_declarator.value, yield_expression,
            ],
        },
        "typescript" => roles! {
            Write => [
                lexical_declaration, using_declaration, variable_declaration,
                arrow_function.parameter, assignment_expression.left, assignment_pattern.left,
                catch_clause.parameter, for_in_statement.left, formal_parameters, import_clause,
                import_specifier.alias, namespace_import, object_assignment_pattern.left,
                optional_parameter, optional_parameter.name, optional_parameter.pattern,
                required_parameter, required_parameter.name, required_parameter.pattern,
                variable_declarator.name,
            ],
            Update => [
                augmented_assignment_expression.left, update_expression.argument,
            ],
            Inherit => [
                array_pattern, object_pattern, pair_pattern.value, parenthesized_expression,
                rest_pattern,
            ],
            Other => [
                enum_declaration.name, export_specifier.name, function_declaration.name,
                function_expression.name, function_signature.name, generator_function.name,
                generator_function_declaration.name, import_specifier.name, index_signature.name,
                internal_module.name, module.name, namespace_export, nested_type_identifier.module,
                type_parameter.name, type_parameters, type_predicate.name,
            ],
            Read => [
                arguments, array, arrow_function.body, as_expression, asserts,
                assignment_expression.right, assignment_pattern.right,
                augmented_assignment_expression.right, await_expression, binary_expression.left,
                binary_expression.right, call_expression.function, computed_property_name,
                decorator, enum_assignment.value, export_specifier.alias, export_statement,
                export_statement.value, expression_statement, extends_clause.value,
                field_definition.value, for_in_statement.right, for_statement.condition,
                for_statement.increment, for_statement.initializer, import_alias,
                import_require_clause, instantiation_expression, member_expression.object,
                nested_identifier.object, new_expression.constructor, non_null_expression, object,
                object_assignment_pattern.right, optional_parameter.value, pair.value,
                required_parameter.value, return_statement, satisfies_expression,
                sequence_expression, spread_element, subscript_expression.index,
                subscript_expression.object, switch_case.value, template_substitution,
                ternary_expression.alternative, ternary_expression.condition,
                ternary_expression.consequence, throw_statement, type_assertion, type_query,
                unary_expression.argument, variable_declarator.value, yield_expression,
            ],
        },
        "zig" => roles! {
            Write => [
                assignment_expression.left, parameter.name, parameters, payload,
            ],
            Inherit => [
                parenthesized_expression,
            ],
            Context => [
                variable_declaration,
            ],
            Other => [
                block_label, break_label, container_field.name, container_field.type,
                error_set_declaration, error_type, field_expression.member, field_initializer.name,
                function_declaration.name, function_declaration.type, function_signature.name,
                function_signature.type, parameter.type, test_declaration,
                variable_declaration.type,
            ],
            Read => [
                address_space, anyframe_type, arguments, array_type, asm_clobbers, asm_expression,
                asm_operand, assignment_expression.right, binary_expression.left,
                binary_expression.right, break_expression, byte_alignment, call_expression.function,
                calling_convention, catch_expression, comptime_expression, container_field,
                continue_expression, dereference_expression, enum_declaration,
                error_union_type.error, error_union_type.ok, expression_statement,
                field_expression.object, field_initializer.value, for_expression, for_statement,
                for_statement.body, if_expression, if_expression.condition, if_statement.body,
                if_statement.condition, index_expression.index, index_expression.object,
                index_expression.sentinel, initializer_list, link_section, nosuspend_expression,
                null_coercion_expression, nullable_type, opaque_declaration, pointer_type,
                range_expression.left, range_expression.right, resume_expression, return_expression,
                slice_type, slice_type.sentinel, struct_declaration, struct_initializer,
                switch_case, switch_expression, try_expression, unary_expression.argument,
                union_declaration, while_expression, while_expression.condition, while_statement,
                while_statement.body, while_statement.condition,
            ],
        },
        _ => roles! {},
    }
}

#[cfg(test)]
mod tests {
    use super::{for_language, parent};
    use crate::extended::tokens::is_variable;
    use serde_json::Value;
    use std::collections::HashSet;

    #[test]
    fn every_identifier_position_has_a_role() {
        for (language, nodes) in [
            ("c", tree_sitter_c::NODE_TYPES),
            ("cpp", tree_sitter_cpp::NODE_TYPES),
            ("csharp", tree_sitter_c_sharp::NODE_TYPES),
            ("dart", tree_sitter_dart::NODE_TYPES),
            ("go", tree_sitter_go::NODE_TYPES),
            ("haskell", tree_sitter_haskell::NODE_TYPES),
            ("java", tree_sitter_java::NODE_TYPES),
            ("javascript", tree_sitter_javascript::NODE_TYPES),
            ("kotlin", tree_sitter_kotlin::NODE_TYPES),
            ("php", tree_sitter_php::PHP_NODE_TYPES),
            ("python", tree_sitter_python::NODE_TYPES),
            ("ruby", tree_sitter_ruby::NODE_TYPES),
            ("rust", tree_sitter_rust::NODE_TYPES),
            ("tsx", tree_sitter_typescript::TSX_NODE_TYPES),
            ("typescript", tree_sitter_typescript::TYPESCRIPT_NODE_TYPES),
            ("zig", tree_sitter_zig::NODE_TYPES),
        ] {
            let nodes: Vec<Value> = serde_json::from_str(nodes).unwrap();
            check(language, &nodes);
        }
    }

    fn check(language: &str, nodes: &[Value]) {
        let table = for_language(language);
        let identifiers = role_bearing_types(language, nodes);
        let mut positions = HashSet::new();
        for node in nodes {
            let kind = parent(node["type"].as_str().unwrap());
            let fields = node["fields"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| (k.as_str(), v));
            for (field, slot) in fields.chain([("", &node["children"])]) {
                let Some(types) = slot["types"].as_array() else {
                    continue;
                };
                positions.insert((kind, field));
                if types.iter().any(|t| {
                    t["named"] == true && identifiers.contains(t["type"].as_str().unwrap())
                }) {
                    assert!(
                        table.contains_key(&(kind, field)),
                        "Missing role for {language} {kind}.{field}"
                    );
                }
            }
        }
        for key in table.keys() {
            assert!(
                positions.contains(key),
                "Unknown position in {language}: {key:?}"
            );
        }
    }

    // node-types.json already inlines hidden productions. Expand the remaining supertypes too.
    fn role_bearing_types<'a>(language: &str, nodes: &'a [Value]) -> HashSet<&'a str> {
        let mut kinds: HashSet<_> = nodes
            .iter()
            .filter_map(|n| n["type"].as_str())
            .filter(|&kind| {
                is_variable(kind) || language == "rust" && kind == "self" || binding_wrapper(kind)
            })
            .collect();
        loop {
            let before = kinds.len();
            for node in nodes {
                if node["subtypes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|t| kinds.contains(t["type"].as_str().unwrap()))
                {
                    kinds.insert(node["type"].as_str().unwrap());
                }
            }
            if kinds.len() == before {
                return kinds;
            }
        }
    }

    fn binding_wrapper(kind: &str) -> bool {
        kind.ends_with("_pattern") && kind != "regex_pattern"
            || kind.ends_with("_declarator")
                && !kind.contains("abstract")
                && kind != "new_declarator"
            || matches!(
                kind,
                "pattern"
                    | "pattern_list"
                    | "parameter"
                    | "field_name"
                    | "field_update"
                    | "dotted_name"
                    | "left_assignment_list"
                    | "expression_list"
                    | "by_ref"
                    | "exception_variable"
            )
    }
}
