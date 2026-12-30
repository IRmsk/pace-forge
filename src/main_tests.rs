use super::write_record_export;
use std::{fs, io::ErrorKind, sync::Barrier, thread};

#[test]
fn concurrent_exports_keep_the_first_file_unless_forced() {
    let directory = std::env::temp_dir().join(format!(
        "pace-forge-export-{}-{:016x}",
        std::process::id(),
        rand::random::<u64>(),
    ));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("records.json");
    let start = Barrier::new(2);
    let (left, right) = thread::scope(|scope| {
        let other = scope.spawn(|| {
            start.wait();
            write_record_export(&path, b"left", false)
        });
        start.wait();
        let result = write_record_export(&path, b"right", false);
        (other.join().unwrap(), result)
    });
    let saved = fs::read(&path);
    let forced = write_record_export(&path, b"replacement", true);
    let replacement = fs::read(&path);
    fs::remove_dir_all(directory).unwrap();

    let (error, expected) = match (left, right) {
        (Ok(()), Err(error)) => (error, b"left".as_slice()),
        (Err(error), Ok(())) => (error, b"right".as_slice()),
        _ => panic!("exactly one export should succeed"),
    };
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(saved.unwrap(), expected);
    forced.unwrap();
    assert_eq!(replacement.unwrap(), b"replacement");
}
