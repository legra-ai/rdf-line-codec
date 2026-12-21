//! The generated files, removed when dropped.

use std::fmt::Write;
use std::path::PathBuf;

/// One generated file and its length, as a directory scan reports it.
pub struct Document {
    pub path: PathBuf,
    pub length: usize,
}

impl Document {
    /// `blocks` resources of 7 statements, about 700 bytes each.
    pub fn text(blocks: usize) -> String {
        let mut text = String::new();
        for index in 0..blocks {
            for property in 0..5 {
                writeln!(
                    text,
                    "<http://example.org/resource/{index}> <http://example.org/vocab#p{property}> \"value {index}\"@en .",
                )
                .expect("a string grows");
            }
            writeln!(
                text,
                "<http://example.org/resource/{index}> <http://example.org/vocab#count> \"{index}\"^^<http://www.w3.org/2001/XMLSchema#integer> .\n\
                 <http://example.org/resource/{index}> <http://example.org/vocab#link> _:b{} .",
                index % 100,
            )
            .expect("a string grows");
        }
        text
    }
}

/// A directory of tiny files and one large one.
pub struct Files {
    directory: PathBuf,
    pub tiny: Vec<Document>,
    pub large: Document,
}

impl Files {
    /// Writes `tiny` files of 1 to 11 blocks and one of `large` blocks.
    pub fn generate(tiny: usize, large: usize) -> Self {
        let directory = std::env::temp_dir().join(format!("rdf-many-files-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("writable temporary directory");
        let write = |name: String, text: &str| {
            let path = directory.join(name);
            std::fs::write(&path, text).expect("writable file");
            Document {
                path,
                length: text.len(),
            }
        };
        let texts: Vec<String> = (1..=11).map(Document::text).collect();
        // A stride coprime to the sizes mixes them.
        let tiny = (0..tiny)
            .map(|index| write(format!("{index:05}"), &texts[index * 7 % 11]))
            .collect();
        let large = write("large".to_owned(), &Document::text(large));
        Self {
            directory,
            tiny,
            large,
        }
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // A leftover temporary directory harms no result.
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
