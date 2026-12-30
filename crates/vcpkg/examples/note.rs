//! Prints the fingerprint of the version of vcpkg that `lib.rs` names.

fn main() -> Result<(), clover_libraries::Problem> {
    let files = clover_vcpkg::download_list(&clover_libraries::Watch::default())?;
    println!(
        "{} files: {}",
        files.len(),
        clover_libraries::fingerprint(&files)
    );
    Ok(())
}
