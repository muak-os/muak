#![expect(
    clippy::inline_modules,
    reason = "generated protobuf modules are included inline"
)]

pub mod connector;
pub(crate) mod upload;

// The modules below contain machine-generated protobuf/tonic code, so the
// strict workspace lints are allowed here rather than in the generated output.
#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod process_service {
    tonic::include_proto!("muak.process.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod vm_service {
    tonic::include_proto!("muak.vm.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod provision_service {
    tonic::include_proto!("muak.provision.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::module_name_repetitions,
    clippy::must_use_candidate,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub mod auth_service {
    tonic::include_proto!("muak.auth.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod security_service {
    tonic::include_proto!("muak.security.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod log_service {
    tonic::include_proto!("muak.log.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod version_service {
    tonic::include_proto!("muak.version.v1");
}

#[allow(
    clippy::absolute_paths,
    clippy::allow_attributes,
    clippy::allow_attributes_without_reason,
    clippy::doc_markdown,
    clippy::doc_paragraphs_missing_punctuation,
    clippy::empty_structs_with_brackets,
    clippy::enum_variant_names,
    clippy::excessive_nesting,
    clippy::impl_trait_in_params,
    clippy::missing_const_for_fn,
    clippy::module_name_repetitions,
    clippy::must_use_without_reason,
    clippy::pattern_type_mismatch,
    clippy::std_instead_of_core,
    clippy::trivially_copy_pass_by_ref,
    clippy::arbitrary_source_item_ordering,
    unnameable_types,
    unreachable_pub,
    unused_qualifications,
    reason = "generated protobuf code"
)]
pub(crate) mod service_service {
    tonic::include_proto!("muak.service.v1");
}

pub(crate) use connector::{connect, connect_tls_insecure, connect_tls_pinned};
