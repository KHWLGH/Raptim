use raptim::{
    icons::{self, Cache, IconKey},
    model::{Entry, Export, ShowMode, Target},
    paths,
    search::SearchIndex,
    storage::{self, Store},
};
use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fs,
    hint::black_box,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const WARMUPS: usize = 3;
const RUNS: usize = 15;
const GROUPS: usize = 5;
const CATEGORIES_PER_GROUP: usize = 4;
const QUERIES: [&str; 6] = ["计算", "jisuanqi", "jsq", "vsc", "code 工具", "zzzznomatch"];

struct Dataset {
    entries: Vec<Entry>,
    icon: Vec<u8>,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("perf_bench: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        return run_benchmarks();
    }
    if args.len() == 2 && args[0] == "--export-fixture" {
        return export_fixture(Path::new(&args[1]));
    }
    Err("usage: perf_bench [--export-fixture <dir>]".into())
}

fn export_fixture(directory: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(directory)?;
    let database = directory.join("raptim.db");
    if database.exists() {
        return Err(format!("refusing to overwrite {}", database.display()).into());
    }
    let data = make_dataset(300)?;
    let mut store = create_store(&database, &data.entries)?;
    let entry_count = store.entries_meta()?.0.len();
    drop(store);
    println!(
        "FIXTURE\t{}\t{}\t{}\t{}",
        database.display(),
        entry_count,
        GROUPS * CATEGORIES_PER_GROUP,
        data.icon.len()
    );
    Ok(())
}

fn run_benchmarks() -> Result<(), Box<dyn Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("target/perf-bench-{}", std::process::id()));
    fs::create_dir_all(&root)?;

    println!("ENV\trustc\t{}", env!("RAPTIM_RUST_VERSION"));
    let abi = if cfg!(target_env = "gnu") {
        "gnu"
    } else {
        "msvc"
    };
    println!("ENV\ttarget\t{}-pc-windows-{abi}", std::env::consts::ARCH);
    if let Ok(cpu) = std::env::var("PROCESSOR_IDENTIFIER") {
        println!("ENV\tcpu\t{cpu}");
    }
    println!("ENV\twarmups\t{WARMUPS}");
    println!("ENV\truns\t{RUNS}");
    println!("ENV\tp95\tlinear interpolation, (n-1)*0.95");

    let mut links = String::new();
    for i in 0..500 {
        links.push_str(&format!(
            "https://example.com/docs/{i}?q=Raptim#section\r\n"
        ));
    }
    measure("url_drop_parse_500", || {
        let start = Instant::now();
        let entries = raptim::importing::url_entries(black_box(&links), 1).expect("parse links");
        assert_eq!(black_box(entries).len(), 500);
        start.elapsed()
    });

    for count in [300, 1000] {
        let dataset = make_dataset(count)?;
        println!("ENV\ticon_png_bytes_{count}\t{}", dataset.icon.len());
        let db_path = root.join(format!("dataset-{count}.db"));
        let mut store = create_store(&db_path, &dataset.entries)?;
        bench_open(count, &db_path)?;
        bench_meta(count, &db_path)?;
        bench_search(count, &dataset.entries)?;
        bench_queries(count, &dataset.entries)?;
        bench_icons(count, &store, &dataset.entries)?;
        bench_projection(count, &dataset.entries, &db_path)?;
        bench_export_validate(count, &store)?;
        let existing_link = &dataset.entries[3..4];
        measure(&format!("duplicate_link_{count}"), || {
            let start = Instant::now();
            assert_eq!(store.add_entries(existing_link).unwrap(), (0, 1));
            start.elapsed()
        });

        if count == 300 {
            bench_add_entries(&root, &dataset.entries)?;
        }
        drop(store);
    }

    fs::remove_dir_all(&root)?;
    Ok(())
}

fn make_dataset(count: usize) -> Result<Dataset, Box<dyn Error>> {
    let icon = make_icon()?;
    let per_category = count / (GROUPS * CATEGORIES_PER_GROUP);
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let category = index / per_category;
        let group = category / CATEGORIES_PER_GROUP;
        let category_in_group = category % CATEGORIES_PER_GROUP;
        let name = match index % 10 {
            0 => "计算器 Calculator".to_owned(),
            1 => "VisualStudioCode 代码工具".to_owned(),
            2 => "文件管理器 FileManager".to_owned(),
            3 => "浏览器 WebBrowser".to_owned(),
            4 => "Terminal 终端".to_owned(),
            5 => "桌面文件夹 DesktopFolder".to_owned(),
            6 => "网络链接 WebLink".to_owned(),
            7 => "快捷方式 Shortcut".to_owned(),
            8 => "画图 PaintTool".to_owned(),
            _ => "代码 工具 CodeTools".to_owned(),
        };
        let target = make_target(index);
        entries.push(Entry {
            icon: icon.clone(),
            id: (index + 1) as i64,
            collection_id: category_id(group, category_in_group),
            name: format!("{name} {:04}", index + 1),
            aliases: format!("别名{:04} Alias{:04} 工具 jsq", index + 1, index + 1),
            notes: format!(
                "基准项目 {:04} deterministic note for index {}",
                index + 1,
                index % 37
            ),
            target,
            position: (index % per_category) as i64,
        });
    }
    Ok(Dataset { entries, icon })
}

fn make_icon() -> Result<Vec<u8>, Box<dyn Error>> {
    let mut image = icons::RgbaBuffer::new(128, 128);
    for y in 0u32..128 {
        for x in 0u32..128 {
            let cell_x = x / 16;
            let cell_y = y / 16;
            let cell = cell_x
                .wrapping_mul(0x45d9f3b)
                .wrapping_add(cell_y.wrapping_mul(0x119de1f3))
                .wrapping_add((cell_x ^ cell_y).wrapping_mul(0x3449));
            let texture = (cell ^ (cell >> 11) ^ (cell >> 19)) & 0xff;
            let r = x.wrapping_mul(3).wrapping_add(y).wrapping_add(texture);
            let g = x.wrapping_add(y.wrapping_mul(2)).wrapping_add(texture / 2);
            let b = x
                .wrapping_mul(2)
                .wrapping_add(y.wrapping_mul(3))
                .wrapping_add(255u32.wrapping_sub(texture));
            image.put_pixel(x, y, [r as u8, g as u8, b as u8, 255]);
        }
    }
    Ok(icons::encode(image)?)
}

fn make_target(index: usize) -> Target {
    match index % 6 {
        0 => Target::Program {
            path: format!(r"C:\Benchmark\Program{index}.exe"),
            arguments: format!("--sample {index}"),
            working_dir: r"C:\Benchmark".to_owned(),
            elevated: index.is_multiple_of(2),
            show: ShowMode::Normal,
        },
        1 => Target::File {
            path: format!(r"C:\Benchmark\File{index}.txt"),
        },
        2 => Target::Folder {
            path: format!(r"C:\Benchmark\Folder{index}"),
        },
        3 => Target::Url {
            url: format!("https://example.com/benchmark/{index}"),
        },
        4 => Target::Shortcut {
            path: format!(r"C:\Benchmark\Shortcut{index}.lnk"),
            show: ShowMode::Maximized,
        },
        _ => Target::App {
            aumid: format!("Benchmark.App{index}!App"),
        },
    }
}

fn category_id(group: usize, category: usize) -> i64 {
    (2 + group * (CATEGORIES_PER_GROUP + 1) + category) as i64
}

fn create_store(path: &Path, entries: &[Entry]) -> Result<Store, Box<dyn Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut store = Store::open(path)?;
    store.save_collection(Some(1), None, "Group 01")?;
    store.save_collection(Some(2), Some(1), "Category 01")?;
    for group in 0..GROUPS {
        let group_id = if group == 0 {
            1
        } else {
            store.save_collection(None, None, &format!("Group {:02}", group + 1))?
        };
        let collections = store.collections()?;
        let first_category = collections
            .iter()
            .find(|collection| collection.parent_id == Some(group_id))
            .ok_or("new group has no initial category")?;
        store.save_collection(
            Some(first_category.id),
            Some(group_id),
            &format!("Category {:02}", 1),
        )?;
        for category in 1..CATEGORIES_PER_GROUP {
            store.save_collection(
                None,
                Some(group_id),
                &format!("Category {:02}", category + 1),
            )?;
        }
    }
    if !entries.is_empty() {
        let (added, skipped) = store.add_entries(entries)?;
        if added != entries.len() || skipped != 0 {
            return Err(format!("fixture insert added {added}, skipped {skipped}").into());
        }
    }
    Ok(store)
}

fn bench_open(count: usize, path: &Path) -> Result<(), Box<dyn Error>> {
    measure(&format!("store_open_{count}"), || {
        let start = Instant::now();
        let mut store = Store::open(path).expect("open benchmark database");
        let state = store.take_initial_state().expect("take initial state");
        black_box((
            state.collections.len(),
            state.entries.len(),
            state.has_icon.len(),
        ));
        black_box(&mut store);
        start.elapsed()
    });
    Ok(())
}

fn bench_meta(count: usize, path: &Path) -> Result<(), Box<dyn Error>> {
    let mut store = Store::open(path)?;
    black_box(store.take_initial_state()?);
    measure(&format!("entries_meta_{count}"), || {
        let start = Instant::now();
        let entries = store.entries_meta().expect("refresh entry metadata");
        black_box((entries.0.len(), entries.1.len()));
        start.elapsed()
    });
    Ok(())
}

fn bench_add_entries(root: &Path, entries: &[Entry]) -> Result<(), Box<dyn Error>> {
    let mut run = 0usize;
    measure("add_entries_300", || {
        let path = root.join(format!("add-{run}.db"));
        run += 1;
        let mut store = create_store(&path, &[]).expect("prepare fresh add database");
        let start = Instant::now();
        let added = store.add_entries(entries).expect("add benchmark entries");
        black_box(added);
        start.elapsed()
    });
    Ok(())
}

fn bench_search(count: usize, entries: &[Entry]) -> Result<(), Box<dyn Error>> {
    measure(&format!("search_sync_cold_{count}"), || {
        let start = Instant::now();
        let mut index = SearchIndex::default();
        index.sync(entries);
        black_box(&index);
        start.elapsed()
    });
    let mut index = SearchIndex::default();
    index.sync(entries);
    measure(&format!("search_sync_noop_{count}"), || {
        let start = Instant::now();
        index.sync(entries);
        black_box(&index);
        start.elapsed()
    });
    Ok(())
}

fn bench_queries(count: usize, entries: &[Entry]) -> Result<(), Box<dyn Error>> {
    let mut index = SearchIndex::default();
    index.sync(entries);
    let mut timings = Vec::with_capacity(WARMUPS + RUNS);
    for _ in 0..(WARMUPS + RUNS) {
        let start = Instant::now();
        for query in QUERIES {
            black_box(index.query(query, entries));
        }
        timings.push(start.elapsed());
    }
    print_samples(
        &format!("search_query_{count}_total"),
        &timings[WARMUPS..],
        1.0,
    );
    print_samples(
        &format!("search_query_{count}_per_query"),
        &timings[WARMUPS..],
        1.0 / QUERIES.len() as f64,
    );
    Ok(())
}

fn bench_icons(count: usize, store: &Store, entries: &[Entry]) -> Result<(), Box<dyn Error>> {
    for edge in [48, 64] {
        measure(&format!("icons_viewport_36_{edge}px_{count}"), || {
            let start = Instant::now();
            let mut cache = Cache::new(|| {});
            cache.set_target_edge(edge);
            let visible: HashSet<i64> = entries.iter().take(36).map(|entry| entry.id).collect();
            let mut keys = HashMap::with_capacity(visible.len());
            for entry in entries.iter().take(36) {
                let bytes = store.icon_bytes(entry.id).expect("read icon blob");
                let fingerprint = icons::fingerprint(&bytes);
                keys.insert(
                    entry.id,
                    IconKey {
                        fingerprint,
                        index: entry.position as usize,
                    },
                );
                cache.request_owned(entry.id, fingerprint, bytes);
            }
            let mut ready = HashSet::new();
            let deadline = start + Duration::from_secs(30);
            while ready.len() < visible.len() {
                ready.extend(cache.drain(&keys, &visible));
                assert!(Instant::now() < deadline, "icon viewport decode timed out");
                if ready.len() < visible.len() {
                    std::thread::sleep(Duration::from_micros(100));
                }
            }
            black_box(ready.len());
            start.elapsed()
        });
    }
    Ok(())
}

fn bench_projection(count: usize, entries: &[Entry], path: &Path) -> Result<(), Box<dyn Error>> {
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    measure(&format!("row_project_{count}"), || {
        let start = Instant::now();
        let rows: Vec<_> = entries
            .iter()
            .map(|entry| {
                (
                    paths::display_target(&entry.target, base),
                    entry.list_detail(),
                )
            })
            .collect();
        black_box(rows);
        start.elapsed()
    });
    Ok(())
}

fn bench_export_validate(count: usize, store: &Store) -> Result<(), Box<dyn Error>> {
    measure(&format!("export_validate_{count}"), || {
        let start = Instant::now();
        let exported = store.export().expect("export library");
        let json = serde_json::to_string(&exported).expect("serialize export");
        let parsed: Export = serde_json::from_str(&json).expect("parse export");
        storage::validate_export(&parsed).expect("validate export");
        black_box(json.len());
        start.elapsed()
    });
    Ok(())
}

fn measure(name: &str, mut run: impl FnMut() -> Duration) {
    for _ in 0..WARMUPS {
        black_box(run());
    }
    let timings: Vec<_> = (0..RUNS).map(|_| run()).collect();
    print_samples(name, &timings, 1.0);
}

fn print_samples(name: &str, timings: &[Duration], multiplier: f64) {
    let mut values: Vec<f64> = timings
        .iter()
        .map(|duration| duration.as_nanos() as f64 * multiplier)
        .collect();
    values.sort_by(f64::total_cmp);
    let median = percentile(&values, 0.5);
    let p95 = percentile(&values, 0.95);
    println!("RESULT\t{name}\t{median:.3}\t{p95:.3}\tns");
}

fn percentile(sorted_values: &[f64], fraction: f64) -> f64 {
    let position = fraction * (sorted_values.len() - 1) as f64;
    let lower = position.floor() as usize;
    let upper = position.ceil() as usize;
    let weight = position - lower as f64;
    sorted_values[lower] * (1.0 - weight) + sorted_values[upper] * weight
}
