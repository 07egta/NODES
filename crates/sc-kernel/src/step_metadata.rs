//! STEP product/occurrence labels for the traditional AP214/AP242 product-definition
//! assembly representation. Separate from shape conversion and from the shared IGES result.
use std::collections::HashSet;

use crate::step_in::p21::{self, Entity, Param};
use crate::{KernelError, Result};

/// Authored fields of PRODUCT, PRODUCT_DEFINITION_FORMATION and PRODUCT_DEFINITION.
/// Optional text distinguishes an omitted value ($) from a present empty string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepProductFields {
    pub product_id: String,
    pub description: Option<String>,
    pub formation_id: String,
    pub formation_description: Option<String>,
    pub definition_id: String,
    pub definition_description: Option<String>,
}

/// Authored fields of NEXT_ASSEMBLY_USAGE_OCCURRENCE (excluding its display name).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepOccurrenceFields {
    pub id: String,
    pub description: Option<String>,
    pub reference_designator: Option<String>,
}

/// One metadata row per product definition. Entity numbers are local to the source
/// STEP document, not persistent identifiers across files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepProductRecord {
    pub definition_entity: u64,
    pub formation_entity: u64,
    pub product_entity: u64,
    pub name: String,
    pub fields: StepProductFields,
}

/// One row per direct assembly occurrence, including occurrences of subassemblies
/// without any bodies of their own. Link by definition entity, never by display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepOccurrenceRecord {
    pub entity: u64,
    pub parent_definition: u64,
    pub child_definition: u64,
    pub name: String,
    pub fields: StepOccurrenceFields,
}

/// Metadata graph of direct product definitions and their direct assembly usages.
/// This is not an expanded occurrence tree: repeated instances share definitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepAssemblyMetadata {
    pub products: Vec<StepProductRecord>,
    pub occurrences: Vec<StepOccurrenceRecord>,
}

/// Metadata for one entry of the caller's ExportProduct slice. Child metadata is
/// positional, in the same order as ExportProduct::children.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepExportProductMetadata {
    pub fields: StepProductFields,
    pub occurrences: Vec<StepOccurrenceFields>,
}

fn invalid(id: u64, field: &str) -> KernelError {
    KernelError::Invalid(format!("STEP product metadata: #{id} invalid or unsupported {field}"))
}

fn required(params: &[Param], index: usize, id: u64, field: &str) -> Result<String> {
    params.get(index).and_then(Param::as_str).map(str::to_owned).ok_or_else(|| invalid(id, field))
}

fn optional(params: &[Param], index: usize, id: u64, field: &str) -> Result<Option<String>> {
    match params.get(index) {
        Some(Param::Null) => Ok(None),
        Some(Param::Str(s)) => Ok(Some(s.clone())),
        _ => Err(invalid(id, field)),
    }
}

fn reference(params: &[Param], index: usize, id: u64, field: &str) -> Result<u64> {
    params.get(index).and_then(Param::as_ref_id).ok_or_else(|| invalid(id, field))
}

fn simple<'a>(entity: Option<&'a Entity>, kinds: &[&str], id: u64) -> Result<&'a [Param]> {
    entity
        .filter(|e| !e.is_complex() && kinds.contains(&e.name()))
        .map(Entity::params)
        .ok_or_else(|| invalid(id, "referenced product entity type"))
}

// One definition can refer to the same very long PRODUCT string repeatedly.
// Charge copied text per result row, not just per source entity.
fn charge_text(params: &[Param], count: usize, total: &mut usize) -> Result<()> {
    for value in params.iter().take(count).filter_map(Param::as_str) {
        *total = total.saturating_add(value.len());
        if *total > 32 << 20 {
            return Err(KernelError::Invalid("STEP product metadata text budget exceeded".into()));
        }
    }
    Ok(())
}

/// Read authored labels and direct occurrence links using the existing Part 21 parser.
/// Supports simple PRODUCT_DEFINITION chains and NEXT_ASSEMBLY_USAGE_OCCURRENCE /
/// ASSEMBLY_COMPONENT_USAGE referencing local product definitions. This API does not
/// convert geometry, expand an assembly, or interpret general properties or PMI.
/// It deliberately rejects duplicate entity numbers and malformed supported chains.
pub fn step_read_product_metadata(text: &str) -> Result<StepAssemblyMetadata> {
    let watch = crate::watch::current();
    let cancelled = || watch.as_ref().is_some_and(|w| w.cancelled());
    let ex = match p21::parse(text) {
        Ok(ex) => ex,
        Err(_) if cancelled() => return Err(crate::watch::cancelled_error("STEP product metadata")),
        Err(e) => return Err(KernelError::Invalid(e)),
    };
    if let Some(id) = ex.duplicates.first() {
        return Err(invalid(*id, "duplicate entity number"));
    }
    let mut result = StepAssemblyMetadata::default();
    // Do not expand repeated subassemblies or clone unbounded numbers of labels.
    const MAX_ROWS: usize = 100_000;
    let mut text_bytes = 0;
    for (i, (&id, entity)) in ex.entities.iter().enumerate() {
        if i % 4096 == 0 && cancelled() {
            return Err(crate::watch::cancelled_error("STEP product metadata"));
        }
        if entity.has("PRODUCT_DEFINITION") {
            let p = simple(Some(entity), &["PRODUCT_DEFINITION"], id)?;
            let formation = reference(p, 2, id, "formation")?;
            let f = simple(ex.get(formation), &["PRODUCT_DEFINITION_FORMATION", "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"], formation)?;
            let product = reference(f, 2, formation, "of_product")?;
            let q = simple(ex.get(product), &["PRODUCT"], product)?;
            charge_text(q, 3, &mut text_bytes)?;
            charge_text(f, 2, &mut text_bytes)?;
            charge_text(p, 2, &mut text_bytes)?;
            result.products.push(StepProductRecord {
                definition_entity: id,
                formation_entity: formation,
                product_entity: product,
                name: required(q, 1, product, "product name")?,
                fields: StepProductFields {
                    product_id: required(q, 0, product, "product id")?,
                    description: optional(q, 2, product, "product description")?,
                    formation_id: required(f, 0, formation, "formation id")?,
                    formation_description: optional(f, 1, formation, "formation description")?,
                    definition_id: required(p, 0, id, "definition id")?,
                    definition_description: optional(p, 1, id, "definition description")?,
                },
            });
        } else if entity.has("NEXT_ASSEMBLY_USAGE_OCCURRENCE") || entity.has("ASSEMBLY_COMPONENT_USAGE") {
            let p = simple(Some(entity), &["NEXT_ASSEMBLY_USAGE_OCCURRENCE", "ASSEMBLY_COMPONENT_USAGE"], id)?;
            charge_text(p, 6, &mut text_bytes)?;
            result.occurrences.push(StepOccurrenceRecord {
                entity: id,
                parent_definition: reference(p, 3, id, "parent definition")?,
                child_definition: reference(p, 4, id, "child definition")?,
                name: required(p, 1, id, "occurrence name")?,
                fields: StepOccurrenceFields {
                    id: required(p, 0, id, "occurrence id")?,
                    description: optional(p, 2, id, "occurrence description")?,
                    reference_designator: optional(p, 5, id, "reference designator")?,
                },
            });
        }
        if result.products.len() + result.occurrences.len() > MAX_ROWS {
            return Err(KernelError::Invalid("STEP product metadata row limit exceeded".into()));
        }
    }
    let definitions: HashSet<_> = result.products.iter().map(|p| p.definition_entity).collect();
    for o in &result.occurrences {
        if !definitions.contains(&o.parent_definition) || !definitions.contains(&o.child_definition) {
            return Err(invalid(o.entity, "nonlocal or unsupported occurrence definition"));
        }
    }
    result.products.sort_by_key(|p| p.definition_entity);
    result.occurrences.sort_by_key(|o| o.entity);
    if cancelled() {
        return Err(crate::watch::cancelled_error("STEP product metadata"));
    }
    Ok(result)
}

/// The existing writer drops ASCII controls and currently emits supplementary
/// characters as surrogate pairs. Do not silently lose or misencode explicit metadata.
fn valid_text(s: &str) -> bool {
    !s.chars().any(|c| c.is_ascii_control() || u32::from(c) > 0xffff)
}

pub(crate) fn validate_export_metadata(
    products: &[crate::step_out::ExportProduct<'_>],
    root: usize,
    metadata: &[StepExportProductMetadata],
) -> Result<()> {
    if products.len() != metadata.len() || root >= products.len() {
        return Err(KernelError::Invalid("STEP metadata must match the product slice and root".into()));
    }
    let mut reachable = vec![false; products.len()];
    let mut todo = vec![root];
    while let Some(i) = todo.pop() {
        if i >= products.len() {
            return Err(KernelError::Invalid("bad STEP metadata component reference".into()));
        }
        if !reachable[i] {
            reachable[i] = true;
            todo.extend(products[i].children.iter().map(|c| c.0));
        }
    }
    if reachable.iter().any(|r| !r) {
        return Err(KernelError::Invalid("STEP metadata contains products unreachable from the selected root".into()));
    }
    for (i, (product, m)) in products.iter().zip(metadata).enumerate() {
        if product.children.len() != m.occurrences.len() {
            return Err(KernelError::Invalid(format!("STEP metadata occurrence count differs for product {i}")));
        }
        let f = &m.fields;
        let strings = [
            Some(product.name.as_str()),
            Some(f.product_id.as_str()),
            f.description.as_deref(),
            Some(f.formation_id.as_str()),
            f.formation_description.as_deref(),
            Some(f.definition_id.as_str()),
            f.definition_description.as_deref(),
        ];
        if !strings.into_iter().flatten().all(valid_text) {
            return Err(KernelError::Invalid(format!("STEP product {i} metadata contains an unsupported character")));
        }
        let mut designators = HashSet::new();
        for ((_, _, name), o) in product.children.iter().zip(&m.occurrences) {
            if ![Some(name.as_str()), Some(o.id.as_str()), o.description.as_deref(), o.reference_designator.as_deref()]
                .into_iter()
                .flatten()
                .all(valid_text)
            {
                return Err(KernelError::Invalid(format!("STEP occurrence of product {i} has an unsupported character")));
            }
            if let Some(d) = &o.reference_designator
                && !designators.insert(d)
            {
                return Err(KernelError::Invalid(format!("duplicate STEP reference designator in product {i}")));
            }
        }
    }
    Ok(())
}
