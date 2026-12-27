//! STL, text or binary.

use super::{
    ExportScope, ExportSpec, FormatReader, FormatSpec, FormatWriter, ImportSpec, ImportTarget, Imported, ReadOptions, Role, STL_ENCODING, SourceFile,
    WriteKind, WriteRequest,
};
use cad_values::Vec3;

use crate::{IoError, Mesh, MeshFailures, MeshObject, Result};

pub static FORMAT: FormatSpec = FormatSpec {
    id: "stl",
    label: "STL",
    extensions: &["stl"],
    role: Role::Artifact,
    writes: &[&BINARY, &ASCII],
    import: Some(ImportSpec {
        target: ImportTarget::Mesh,
        options: &[],
        native_only: false,
        also_as: &[],
        also_takes: &["units"],
        reader: Some(&Reader),
    }),
    export: Some(ExportSpec { command: "file.export", format: None, options: &[STL_ENCODING], scope: ExportScope::Bodies, lossless: false }),
};

pub(super) static BINARY: WriteKind = WriteKind {
    names: &["stl"],
    reply: "StlBinary",
    label: "STL",
    extension: "stl",
    takes: &["flat_faces", "lay_on_print_faces", "visible_only"],
    thumbnail: false,
    writer: &Stl { binary: true },
    cadmpeg: None,
};
pub(super) static ASCII: WriteKind = WriteKind {
    names: &["stla", "stl-ascii"],
    reply: "StlAscii",
    label: "STL",
    extension: "stl",
    takes: &["flat_faces", "lay_on_print_faces", "visible_only", "solids"],
    thumbnail: false,
    writer: &Stl { binary: false },
    cadmpeg: None,
};

struct Reader;

impl FormatReader for Reader {
    fn read(&self, file: &mut SourceFile<'_>, _want: ImportTarget, options: &ReadOptions) -> Result<Imported> {
        let stem = crate::mesh_stem(file.path);
        let (facets, left_out) = crate::read_stl_counting(file.bytes)?;
        if facets.is_empty() {
            return Err(IoError::Invalid("STL has no triangles".into()));
        }
        let n = u32::try_from(facets.len()).map_err(|_| IoError::Invalid("STL too large".into()))?;
        let corners: Vec<[u32; 3]> = (0..n).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect();
        // Welded as read, each corner taken from the file's own single-precision numbers: a copy
        // of every corner first was the most memory an insert took (6.6 GB of 15.6 for a scan of
        // 92 million triangles). The same points, kept in the same order, as welding the copy.
        let corner = |i: usize| {
            facets.get(i / 3).and_then(|t| t.get(i % 3)).map_or(Vec3::ZERO, |v| Vec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2])))
        };
        let (positions, triangles) =
            solidcraft_kernel::weld_exact_with(corner, facets.len() * 3, &corners).map_err(|e| IoError::Invalid(format!("mesh `{stem}`: {e}")))?;
        // Freed before the body is built from the copy.
        drop((facets, corners));
        let object = MeshObject { name: stem, positions, triangles, ..Default::default() };
        crate::mesh_objects_read(vec![object], left_out.warnings(), file.path, options.mm_per_unit, true)
    }
}

struct Stl {
    binary: bool,
}

impl FormatWriter for Stl {
    /// Each body welded on its own (as for 3MF), so shared vertices are written identically and
    /// the file is closed where faces meet.
    fn write(&self, what: &WriteRequest<'_>) -> Result<(Vec<u8>, Vec<String>)> {
        let sel = what.selected()?;
        let (items, notes) = crate::per_placed_body(&sel, MeshFailures::KeepSuccessfulBodies, |b, body| {
            let (m, mut n) = crate::body_mesh(b, body, what.quality)?;
            let (positions, triangles, note) = crate::weld_body_mesh(&b.body, &m.positions, &m.triangles, self.binary);
            if let Some(note) = note {
                n.push(format!("{}: {note}", b.name));
            } else if self.binary && !crate::has_surviving_facets(&positions, &triangles, true) {
                n.push(format!("{}: every triangle collapsed at 32-bit float precision; no facets written", b.name));
            }
            Ok((Mesh { positions, triangles, ..Mesh::default() }, n))
        })?;
        let meshes: Vec<Mesh> = items.into_iter().map(|(_, m)| m).collect();
        if !self.binary {
            return Ok((crate::stl_ascii(&meshes, what.name).into_bytes(), notes));
        }
        let bytes = crate::stl_binary(&meshes, what.name);
        if crate::stl_binary_facet_count(&bytes) == 0 {
            return Err(IoError::Invalid("STL export produced no triangles at 32-bit float precision".into()));
        }
        Ok((bytes, notes))
    }
}
