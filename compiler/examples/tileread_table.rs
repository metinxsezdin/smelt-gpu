//! Prints the tile read words built from the INTR-NOTES 7 fields, one line "off words dest word" (local check aid).
fn main() {
    for off in 0..8 {
        for words in 1..=2 {
            for dest in 0..3 {
                if let Ok(w) = smelt_shaderc::isel::tile_read_word(off, words, dest) {
                    println!("{off} {words} {dest} {w:08x}");
                }
            }
        }
    }
}
