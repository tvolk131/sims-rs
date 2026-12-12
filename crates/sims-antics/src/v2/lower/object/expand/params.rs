//! The object's GUID (and its variants') and its constant parameters' values.

use super::merge::{MemberDecls, ObjectUnits};
use super::*;

/// The object's resolved GUID, its variants' GUIDs and its constant parameters.
pub(super) struct Params {
    pub(super) guid: u32,
    pub(super) variant_guids: Vec<Option<(Span, u32)>>,
    pub(super) i16_params: BTreeMap<String, i16>,
    pub(super) i16_param_order: Vec<String>,
    pub(super) bool_params: BTreeMap<String, bool>,
}

/// Validates the GUID and resolves all parameters (checking unknown, type mismatch, and missing
/// required).
pub(super) fn resolve_params(
    resolved: &ResolvedModule,
    obj: &ObjectDecl,
    guid: &Option<(String, Span, GuidValue)>,
    decls: &MemberDecls,
    units: &ObjectUnits,
) -> Result<Params> {
    let MemberDecls {
        declared_params,
        param_order,
        param_assigns,
        local_consts,
        ..
    } = decls;
    let ObjectUnits {
        variant_decls,
        variant_owners,
        ..
    } = units;
    let guid = match &guid {
        Some((owner, span, value)) => {
            resolve_guid_value(resolved, owner, local_consts, value, *span)?
        }
        None => {
            return Err(Error::at(
                obj.span,
                format!(
                    "object '{}' is missing required 'guid: 0x...;' field",
                    obj.name
                ),
            ));
        }
    };
    let variant_guids = variant_decls
        .iter()
        .zip(variant_owners)
        .map(|(d, owner)| {
            d.guid
                .as_ref()
                .map(|(span, value)| {
                    Ok((
                        *span,
                        resolve_guid_value(resolved, owner, local_consts, value, *span)?,
                    ))
                })
                .transpose()
        })
        .collect::<Result<Vec<_>>>()?;

    for (aname, (aspan, aval)) in param_assigns {
        let Some(slot) = declared_params.get(aname) else {
            return Err(Error::at(
                *aspan,
                format!(
                    "unknown template constant '{aname}' in object '{}' (for a new boolean constant, add ': bool')",
                    obj.name
                ),
            ));
        };
        match (slot.ty, aval) {
            (ParamType::I16, ParamValue::I16(_)) | (ParamType::Bool, ParamValue::Bool(_)) => {}
            (ParamType::I16, ParamValue::Bool(_)) => {
                return Err(Error::at(
                    *aspan,
                    format!("const '{aname}' expects i16, found bool"),
                ));
            }
            (ParamType::Bool, ParamValue::I16(_)) => {
                return Err(Error::at(
                    *aspan,
                    format!("const '{aname}' expects bool, found integer"),
                ));
            }
        }
    }

    let mut i16_params = BTreeMap::new();
    let mut i16_param_order = Vec::new();
    let mut bool_params = BTreeMap::new();
    for pname in param_order {
        let slot = &declared_params[pname];
        let val = match param_assigns.get(pname) {
            Some((_, v)) => *v,
            None => slot.default.ok_or_else(|| {
                Error::at(
                    obj.span,
                    format!(
                        "object '{}' is missing required constant '{}' (declared at {})",
                        obj.name, pname, slot.span
                    ),
                )
            })?,
        };
        match val {
            ParamValue::I16(v) => {
                i16_param_order.push(pname.clone());
                i16_params.insert(pname.clone(), v);
            }
            ParamValue::Bool(b) => {
                bool_params.insert(pname.clone(), b);
            }
        }
    }
    if i16_param_order.len() > 128 {
        return Err(Error::at(
            obj.span,
            format!(
                "object '{}' declares {} i16 params, exceeding BCON 4096 limit of 128",
                obj.name,
                i16_param_order.len()
            ),
        ));
    }
    Ok(Params {
        guid,
        variant_guids,
        i16_params,
        i16_param_order,
        bool_params,
    })
}
