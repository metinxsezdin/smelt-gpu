//! Alone in its process, for the files are read once for all: without them the programs are refused, by the name of the file that is missing.
use smelt_shaderc::inplacefrag::{copy_program, shape_program, COPY, SHAPE};

#[test]
fn without_the_files_all_are_refused_by_name() {
    assert!(smelt_shaderc::captured::read(std::path::Path::new("/no/such/folder")).is_empty());
    for (p, file) in [(copy_program(&COPY), "captured-copy-unpack.bin"), (shape_program(&SHAPE), "captured-shape-unpack.bin"), (smelt_shaderc::blurfrag::program(), "captured-blur-down.bin")] {
        assert!(p.unwrap_err().to_string().contains(file), "{file}");
    }
}
