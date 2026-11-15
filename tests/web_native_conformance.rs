//! Every Web native binding must be supported by the compiler's generic emitter.

#[test]
fn native_lowering_admits_every_bnweb_record() {
    let text = include_str!("../modules/bn/BNWeb.binding");
    let table = bn_ir::binding::BindingTable::parse(text).expect("BNWeb descriptor");
    let refused = table
        .members
        .iter()
        .filter_map(|(member, binding)| match binding {
            bn_ir::binding::MemberBinding::Native(native)
                if !bn_llvm::native_binding_is_supported(native) =>
            {
                Some(member.clone())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(refused.is_empty(), "{refused:?}");
}
