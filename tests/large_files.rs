//! `utils::large` 拆分与 `utils::merge` 合并的集成测试。

use dytes::utils::large::{
    part_name, should_split, should_split_file, split_file, split_file_chunks, SplitOutcome,
    CHUNK_SIZE, SPLIT_THRESHOLD,
};
use dytes::utils::merge::{find_parts, merge_file, merge_parts};
use std::fs;
use std::path::Path;

const MIB: u64 = 1024 * 1024;
const CHUNK: u64 = 4 * MIB;

fn write_pattern(path: &Path, size: u64) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    // 逐字节变化，切片顺序错误或内容截断都能被比出来。
    let data: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
    fs::write(path, data).unwrap();
}

fn read_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

fn part_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn threshold_is_strictly_greater_than_ten_mib() {
    assert_eq!(CHUNK_SIZE, CHUNK);
    assert_eq!(SPLIT_THRESHOLD, 10 * MIB);
    assert!(!should_split(0));
    assert!(!should_split(10 * MIB));
    assert!(should_split(10 * MIB + 1));
}

#[test]
fn should_split_file_reads_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let small = temp.path().join("small.bin");
    write_pattern(&small, 10 * MIB);
    assert!(!should_split_file(&small).unwrap());

    let large = temp.path().join("large.bin");
    write_pattern(&large, 10 * MIB + 1);
    assert!(should_split_file(&large).unwrap());
    assert!(should_split_file(&temp.path().join("missing.bin")).is_err());
}

#[test]
fn split_skips_files_at_or_below_threshold() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("data.bin");
    let parts_dir = temp.path().join("parts");
    write_pattern(&source, 10 * MIB);

    let outcome = split_file(&source, &parts_dir).unwrap();
    assert_eq!(outcome, SplitOutcome::Unchanged { size: 10 * MIB });
    assert!(!outcome.is_split());
    assert!(outcome.parts().is_empty());
    assert!(part_files(&parts_dir).is_empty());
    assert!(find_parts(&parts_dir, "data.bin").is_err());
}

#[test]
fn split_produces_four_mib_parts_in_order() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("data.bin");
    let parts_dir = temp.path().join("parts");
    let size = 10 * MIB + 123;
    write_pattern(&source, size);

    let outcome = split_file(&source, &parts_dir).unwrap();
    let SplitOutcome::Split {
        parts,
        size: reported,
    } = &outcome
    else {
        panic!("应发生拆分: {outcome:?}");
    };
    assert_eq!(*reported, size);
    assert_eq!(parts.len(), 3);
    assert_eq!(part_name("data.bin", 0, parts.len()), "data.bin.part-00000");
    assert_eq!(parts[0].file_name().unwrap(), "data.bin.part-00000");
    assert_eq!(parts[2].file_name().unwrap(), "data.bin.part-00002");

    for (index, part) in parts.iter().enumerate() {
        let expected = if index < 2 { CHUNK } else { size - 2 * CHUNK };
        assert_eq!(
            fs::metadata(part).unwrap().len(),
            expected,
            "{}",
            part.display()
        );
    }

    // 逐片内容等于源文件的对应区间。
    let original = read_bytes(&source);
    let mut offset = 0usize;
    for part in parts {
        let bytes = read_bytes(part);
        assert_eq!(&bytes[..], &original[offset..offset + bytes.len()]);
        offset += bytes.len();
    }
    assert_eq!(offset, original.len());
}

#[test]
fn merge_restores_original_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("data.bin");
    let parts_dir = temp.path().join("parts");
    let size = 10 * MIB + 1;
    write_pattern(&source, size);

    let outcome = split_file(&source, &parts_dir).unwrap();
    assert!(outcome.is_split());

    let merged = temp.path().join("merged.bin");
    let written = merge_file(&parts_dir, "data.bin", &merged, Some(size)).unwrap();
    assert_eq!(written, size);
    assert_eq!(read_bytes(&merged), read_bytes(&source));

    // 显式传入切片列表也能合并。
    let parts = find_parts(&parts_dir, "data.bin").unwrap();
    let merged_manual = temp.path().join("merged-manual.bin");
    assert_eq!(merge_parts(&parts, &merged_manual).unwrap(), size);
    assert_eq!(read_bytes(&merged_manual), read_bytes(&source));
}

#[test]
fn merge_file_rejects_size_mismatch() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("data.bin");
    let parts_dir = temp.path().join("parts");
    let size = 10 * MIB + 1;
    write_pattern(&source, size);
    split_file(&source, &parts_dir).unwrap();

    let merged = temp.path().join("merged.bin");
    assert!(merge_file(&parts_dir, "data.bin", &merged, Some(size + 1)).is_err());
}

#[test]
fn find_parts_rejects_gaps_and_missing_parts() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("data.bin");
    let parts_dir = temp.path().join("parts");
    write_pattern(&source, 12 * MIB);
    split_file(&source, &parts_dir).unwrap();

    // 缺中间一片：序号不连续。
    fs::remove_file(parts_dir.join("data.bin.part-00001")).unwrap();
    assert!(find_parts(&parts_dir, "data.bin").is_err());

    // 全部删除：找不到切片。
    for name in part_files(&parts_dir) {
        fs::remove_file(parts_dir.join(name)).unwrap();
    }
    assert!(find_parts(&parts_dir, "data.bin").is_err());
    assert!(merge_parts(&[], &temp.path().join("empty.bin")).is_err());
}

#[test]
fn split_cleans_stale_parts_from_previous_run() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("data.bin");
    let parts_dir = temp.path().join("parts");

    write_pattern(&source, 13 * MIB);
    let first = split_file(&source, &parts_dir).unwrap();
    assert_eq!(first.parts().len(), 4);

    // 源文件变小后重新拆分：旧的多余切片必须被清理。
    write_pattern(&source, 10 * MIB + 100);
    let second = split_file(&source, &parts_dir).unwrap();
    assert_eq!(second.parts().len(), 3);

    let names = part_files(&parts_dir);
    assert_eq!(names.len(), 3);
    assert!(!names.iter().any(|name| name.ends_with("part-00003")));

    let merged = temp.path().join("merged.bin");
    merge_file(&parts_dir, "data.bin", &merged, Some(10 * MIB + 100)).unwrap();
    assert_eq!(read_bytes(&merged), read_bytes(&source));
}

#[test]
fn split_file_chunks_ignores_threshold() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("small.bin");
    let parts_dir = temp.path().join("parts");
    write_pattern(&source, MIB + 7);

    let parts = split_file_chunks(&source, &parts_dir).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(fs::metadata(&parts[0]).unwrap().len(), MIB + 7);

    // 小于 4 MiB 的文件仍作为 1 片；1 字节文件也一样。
    write_pattern(&source, 1);
    let single = split_file_chunks(&source, &parts_dir).unwrap();
    assert_eq!(single.len(), 1);
    assert_eq!(fs::metadata(&single[0]).unwrap().len(), 1);

    // 空文件切成 0 片。
    let empty = temp.path().join("empty.bin");
    fs::write(&empty, b"").unwrap();
    assert!(split_file_chunks(&empty, &parts_dir).unwrap().is_empty());
}

#[test]
fn part_name_pads_wider_indexes() {
    assert_eq!(part_name("a.bin", 0, 11), "a.bin.part-00000");
    assert_eq!(part_name("a.bin", 99999, 100_000), "a.bin.part-99999");
    assert_eq!(part_name("a.bin", 0, 100_001), "a.bin.part-000000");
}

#[test]
fn merge_reports_missing_part_file() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("data.bin.part-00000");
    let output = temp.path().join("merged.bin");
    assert!(merge_parts(&[missing], &output).is_err());
}
