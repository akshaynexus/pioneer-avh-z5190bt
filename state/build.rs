//! Keep immutable settings and their lookup index in the image. Building
//! both from the same typed input avoids parsing JSON in the ARM arena.
#[path = "src/catalog_fields.rs"]
mod fields;

use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

type Row = fields::Row<String, Vec<String>>;
type Page = fields::Page<String, Vec<Row>>;
type Category = fields::Category<String, Vec<Page>>;

fn main() {
    println!("cargo:rerun-if-changed=pages.json");
    println!("cargo:rerun-if-changed=src/catalog_fields.rs");
    let json = fs::read("pages.json").expect("read menu catalog");
    let groups: Vec<Category> = serde_json::from_slice(&json).expect("invalid menu catalog");
    let mut index = BTreeMap::new();
    let mut out = String::from("static GROUPS: &[Category] = &[\n");
    for (g, group) in groups.iter().enumerate() {
        writeln!(
            out,
            "Category {{ id: {:?}, title: {:?}, icon: {:?}, summary: {:?}, sections: &[",
            group.id, group.title, group.icon, group.summary
        )
        .unwrap();
        for (p, page) in group.sections.iter().enumerate() {
            writeln!(
                out,
                "Page {{ id: {:?}, title: {:?}, icon: {:?}, note: {:?}, rows: &[",
                page.id, page.title, page.icon, page.note
            )
            .unwrap();
            for (r, row) in page.rows.iter().enumerate() {
                // Repeated links keep the same last-occurrence lookup as
                // the previous BTreeMap collected in page order.
                index.insert(&row.id, (g, p, r));
                writeln!(
                    out,
                    concat!(
                    "Row {{ id: {:?}, label: {:?}, kind: Kind::{:?}, unit: {:?}, ",
                    "caption: {:?}, options: &{:?}, initial: {}, min: {}, max: {}, step: {} }},"
                ),
                    row.id,
                    row.label,
                    row.kind,
                    row.unit,
                    row.caption,
                    row.options,
                    row.initial,
                    row.min,
                    row.max,
                    row.step
                )
                .unwrap();
            }
            out.push_str("]},\n");
        }
        out.push_str("]},\n");
    }
    out.push_str("];\nstatic INDEX: &[&Row] = &[\n");
    for (g, p, r) in index.values() {
        writeln!(out, "&GROUPS[{g}].sections[{p}].rows[{r}],").unwrap();
    }
    out.push_str("];\n");
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("pages.rs");
    fs::write(path, out).expect("write compiled menu");
}
