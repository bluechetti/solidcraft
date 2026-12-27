//! PTX, a laser scanner's stations as text.

use super::{FormatReader, FormatSpec, ImportSpec, ImportTarget, Imported, ReadOptions, Role, SourceFile};
use crate::Result;

pub static FORMAT: FormatSpec = FormatSpec {
    id: "ptx",
    label: "PTX point cloud",
    extensions: &["ptx"],
    role: Role::Artifact,
    writes: &[],
    import: Some(ImportSpec {
        target: ImportTarget::PointCloud,
        options: &[],
        native_only: false,
        also_as: &[],
        also_takes: &["units"],
        reader: Some(&Reader),
    }),
    export: None,
};

struct Reader;

impl FormatReader for Reader {
    fn read(&self, file: &mut SourceFile<'_>, _want: ImportTarget, options: &ReadOptions) -> Result<Imported> {
        let cloud = crate::point_cloud::read_scanner(file.bytes, "ptx", options.mm_per_unit, options.max_points)?;
        Ok(Imported::PointCloud(Box::new(cloud)))
    }
}
