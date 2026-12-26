use super::*;
#[test]
fn stale_decodes_are_rejected_and_offscreen_entries_are_evicted() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut cache = Cache::new(move || {
        let _ = tx.send(());
    });
    cache.request(1, fingerprint(b"invalid old icon"), b"invalid old icon");
    rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    cache.drain(
        &std::collections::HashMap::from([(
            1,
            IconKey {
                fingerprint: fingerprint(b"new icon"),
                index: 0,
            },
        )]),
        &Default::default(),
    );
    assert!(cache.entries.is_empty());
    assert!(cache.pending.is_empty());
    for id in 1..=3 {
        cache.entries.insert(
            (id, STORE_MAX),
            Cached {
                key: 0,
                image: Default::default(),
                ghost: OnceLock::new(),
                size: 12 * 1024 * 1024,
                touched: id as u64,
            },
        );
    }
    cache.bytes = 36 * 1024 * 1024;
    cache.drain(&Default::default(), &std::collections::HashSet::from([1]));
    assert!(cache.entries.contains_key(&(1, STORE_MAX)));
    assert!(!cache.entries.contains_key(&(2, STORE_MAX)));
    assert_eq!(cache.bytes, 12 * 1024 * 1024);
}

#[test]
fn decode_bucket_chooses_smallest_covering_bucket_and_clamps_scale() {
    assert_eq!(decode_bucket(24, 1.0), 32);
    assert_eq!(decode_bucket(33, 1.0), 48);
    assert_eq!(decode_bucket(48, 1.0), 48);
    assert_eq!(decode_bucket(49, 1.0), 64);
    assert_eq!(decode_bucket(65, 1.0), 96);
    assert_eq!(decode_bucket(97, 1.0), 128);
    assert_eq!(decode_bucket(128, 4.0), 128);
    assert_eq!(decode_bucket(48, 0.1), 32);
}

#[test]
fn target_physical_edge_rounds_and_clamps_to_store_bounds() {
    assert_eq!(target_physical_edge(36, 1.2), 43);
    assert_eq!(target_physical_edge(24, 1.2), 29);
    assert_eq!(target_physical_edge(48, 1.5), 72);
    assert_eq!(target_physical_edge(16, 0.5), 16);
    assert_eq!(target_physical_edge(18, 0.1), 16);
    assert_eq!(target_physical_edge(48, 4.0), 128);
    assert_eq!(target_physical_edge(128, 2.0), 128);
}

#[test]
fn small_images_reuse_the_decoded_image_as_the_ghost() {
    let png = encode_png_rgba(48, 48);
    let decoded = decode(&png).unwrap();
    assert!(decoded.width() <= 48 && decoded.height() <= 48);
    let ghost = (decoded.width() > 48 || decoded.height() > 48)
        .then(|| resample_premultiplied(&decoded, 36, 36));
    assert!(ghost.is_none());

    let (tx, rx) = std::sync::mpsc::channel();
    let mut cache = Cache::new(move || {
        let _ = tx.send(());
    });
    cache.set_target_edge(48);
    assert!(cache.workers.is_empty());
    let key = fingerprint(&png);
    cache.request_owned(7, key, png.clone());
    assert!(cache.workers.len() >= 2);
    rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let changed = cache.drain(
        &std::collections::HashMap::from([(
            7,
            IconKey {
                fingerprint: key,
                index: 0,
            },
        )]),
        &std::collections::HashSet::from([7]),
    );
    assert_eq!(changed, [7]);
    assert_eq!(cache.entries[&(7, 48)].size, 48 * 48 * 4);
    assert_eq!(cache.get(7).0.dimensions(), cache.get(7).1.dimensions());
}

#[test]
fn display_downscale_preserves_dimensions_aspect_alpha_and_solid_pixels() {
    let solid = RgbaBuffer::from_pixel(128, 128, [31, 72, 119, 143]);
    let square = downscale_for_display(solid, 48);
    assert_eq!(square.dimensions(), (48, 48));
    assert!(
        square
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [31, 72, 119, 143])
    );

    let wide = RgbaBuffer::from_pixel(256, 64, [10, 20, 30, 80]);
    let clamped = downscale_for_display(wide, 48);
    assert_eq!(clamped.dimensions(), (48, 12));
    assert!(
        clamped
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 80)
    );

    let small = RgbaBuffer::from_pixel(32, 32, [50, 100, 150, 200]);
    let upscaled = downscale_for_display(small, 43);
    assert_eq!(upscaled.dimensions(), (43, 43));
    assert!(
        upscaled
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [50, 100, 150, 200])
    );
}

#[test]
fn premultiplied_resampling_preserves_white_edges_without_dark_fringe() {
    for (src_edge, dst_edge) in [(128u32, 43u32), (64, 43), (32, 43)] {
        let mut img = RgbaBuffer::from_pixel(src_edge, src_edge, [0, 0, 0, 0]);
        let lo = src_edge / 4;
        let hi = src_edge - lo;
        for y in lo..hi {
            for x in lo..hi {
                img.put_pixel(x, y, [255, 255, 255, 255]);
            }
        }
        let out = downscale_for_display(img, dst_edge);
        assert_eq!(out.dimensions(), (dst_edge, dst_edge));
        let mut semi_transparent = 0usize;
        for px in out.rgba.as_chunks::<4>().0 {
            if px[3] == 0 {
                assert_eq!(*px, [0, 0, 0, 0]);
            } else if px[3] < 255 {
                semi_transparent += 1;
                assert!(
                    px[0] >= 245 && px[1] >= 245 && px[2] >= 245,
                    "expected bright white semi-transparent pixel at {src_edge}->{dst_edge}, got {px:?}"
                );
            }
        }
        assert!(
            semi_transparent > 0,
            "expected semi-transparent edge pixels for {src_edge}->{dst_edge}"
        );
    }
}

#[test]
fn multi_edge_cache_coexists_and_remove_all_clears_all_edges() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut cache = Cache::new(move || {
        let _ = tx.send(());
    });
    let png = encode_png_rgba(128, 64);
    let key = fingerprint(&png);
    let keys = std::collections::HashMap::from([(
        7,
        IconKey {
            fingerprint: key,
            index: 0,
        },
    )]);
    let visible = std::collections::HashSet::from([(7, 43), (7, 29), (7, 72)]);

    assert!(!cache.touch_or_pending_for(7, key, 43));
    assert!(!cache.touch_or_pending_for(7, key, 29));
    assert!(!cache.touch_or_pending_for(7, key, 72));
    cache.request_owned_for(7, key, 43, png.clone());
    cache.request_owned_for(7, key, 29, png.clone());
    cache.request_owned_for(7, key, 72, png);
    assert!(cache.touch_or_pending_for(7, key, 43));
    assert!(cache.touch_or_pending_for(7, key, 29));
    assert!(cache.touch_or_pending_for(7, key, 72));

    let mut drained = std::collections::HashSet::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while drained.len() < 3 {
        for pair in cache.drain_pairs(&keys, &visible) {
            drained.insert(pair);
        }
        if drained.len() == 3 {
            break;
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for multi-edge icon decode"
        );
        rx.recv_timeout(remaining).unwrap();
    }
    assert_eq!(drained, visible);
    let (img43, ghost43) = cache.get_for(7, 43);
    let (img29, ghost29) = cache.get_for(7, 29);
    // Accessing `get_image_for` does not eagerly materialize the lazy ghost for `edge > 48`.
    let img72_only = cache.get_image_for(7, 72);
    assert_eq!(img72_only.dimensions(), (72, 36));
    assert!(cache.entries[&(7, 72)].ghost.get().is_none());
    let (img72, ghost72) = cache.get_for(7, 72);
    assert!(cache.entries[&(7, 72)].ghost.get().is_some());
    assert_eq!(img43.dimensions(), (43, 22));
    assert_eq!(ghost43.dimensions(), (43, 22));
    assert_eq!(img29.dimensions(), (29, 15));
    assert_eq!(ghost29.dimensions(), (29, 15));
    assert_eq!(img72.dimensions(), (72, 36));
    assert_eq!(ghost72.dimensions(), (36, 18));
    assert!(cache.touch_or_pending_for(7, key, 43));
    assert!(cache.touch_or_pending_for(7, key, 29));
    assert!(cache.touch_or_pending_for(7, key, 72));

    cache.retain_pairs(&std::collections::HashSet::from([(7, 43), (7, 29)]));
    assert_eq!(cache.entries.len(), 2);

    cache.remove_all(&7);
    assert!(cache.entries.is_empty());
    assert_eq!(cache.bytes, 0);
    assert_eq!(cache.get_for(7, 43).0.width, 0);
    assert_eq!(cache.get_for(7, 29).0.width, 0);
    assert_eq!(cache.get_for(7, 72).0.width, 0);

    for (id, edge, touched) in [(1, 43, 1), (2, 29, 2)] {
        cache.entries.insert(
            (id, edge),
            Cached {
                key: 0,
                image: Default::default(),
                ghost: OnceLock::new(),
                size: 10 * 1024 * 1024,
                touched,
            },
        );
    }
    cache.bytes = 20 * 1024 * 1024;
    cache.drain_pairs(
        &Default::default(),
        &std::collections::HashSet::from([(2, 29)]),
    );
    assert!(!cache.entries.contains_key(&(1, 43)));
    assert!(cache.entries.contains_key(&(2, 29)));
    assert_eq!(cache.bytes, 10 * 1024 * 1024);
}

#[test]
fn stale_generation_jobs_are_discarded_without_aba_blank_overwrite() {
    let queue = Arc::new((Mutex::new(JobQueue::default()), Condvar::new()));
    {
        let mut jobs = queue.0.lock().unwrap();
        jobs.jobs.push_back(Job {
            id: 4,
            key: 9,
            edge: 48,
            generation: 1,
            data: b"invalid png data".to_vec(),
        });
        jobs.shutdown = true;
    }
    let active_generation = Arc::new(AtomicU64::new(3));
    let (tx, rx) = std::sync::mpsc::channel();
    icon_worker(
        0,
        WORKER_IDLE_TIMEOUT,
        queue,
        tx,
        active_generation,
        Arc::new(AtomicBool::new(false)),
        Arc::new(Mutex::new(Box::new(|| {}))),
    );
    assert!(rx.try_recv().is_err());

    // Even if a stale result from an earlier generation with the same edge (ABA: 48->64->48)
    // arrives after a valid decode for the current generation, `drain` rejects it.
    let mut cache = Cache::new(|| {});
    cache.set_target_edge(48);
    let old_gen = cache.generation;
    cache.set_target_edge(64);
    cache.set_target_edge(48);
    let current_gen = cache.generation;
    assert_ne!(old_gen, current_gen);

    let png = encode_png_rgba(128, 128);
    let key = fingerprint(&png);
    let good = downscale_for_display(decode(&png).unwrap(), 48);
    cache
        .sender
        .send(Decoded {
            id: 7,
            key,
            edge: 48,
            generation: current_gen,
            image: Some(good),
        })
        .unwrap();
    cache
        .sender
        .send(Decoded {
            id: 7,
            key,
            edge: 48,
            generation: old_gen,
            image: None,
        })
        .unwrap();
    let changed = cache.drain(
        &std::collections::HashMap::from([(
            7,
            IconKey {
                fingerprint: key,
                index: 0,
            },
        )]),
        &std::collections::HashSet::from([7]),
    );
    assert_eq!(changed, [7]);
    let (img, ghost) = cache.get(7);
    assert_eq!(img.dimensions(), (48, 48));
    assert_eq!(img.dimensions(), ghost.dimensions());
}

#[test]
fn changing_target_edge_invalidates_cached_queued_and_pending_icons() {
    let mut cache = Cache::new(|| {});
    cache.entries.insert(
        (3, STORE_MAX),
        Cached {
            key: 9,
            image: Default::default(),
            ghost: OnceLock::new(),
            size: 24,
            touched: 1,
        },
    );
    cache.pending.insert((4, 10, STORE_MAX, cache.generation));
    cache.queue.0.lock().unwrap().jobs.push_back(Job {
        id: 4,
        key: 10,
        edge: STORE_MAX,
        generation: cache.generation,
        data: vec![1, 2, 3],
    });
    cache.bytes = 24;

    assert!(cache.set_target_edge(64));
    assert_eq!(cache.target_edge, 64);
    assert!(cache.entries.is_empty());
    assert!(cache.pending.is_empty());
    assert!(cache.queue.0.lock().unwrap().jobs.is_empty());
    assert_eq!(cache.bytes, 0);
    assert!(!cache.set_target_edge(64));
    assert!(cache.set_target_edge(0));
    assert_eq!(cache.target_edge, 32);
    assert!(cache.set_target_edge(u32::MAX));
    assert_eq!(cache.target_edge, STORE_MAX);
}

fn encode_png_rgba(width: u32, height: u32) -> Vec<u8> {
    let img = RgbaBuffer::from_pixel(width, height, [0, 120, 212, 255]);
    wic::encode_png(&img).unwrap()
}

fn encode_png_rgb(width: u32, height: u32) -> Vec<u8> {
    #[cfg(windows)]
    {
        wic::encode_24bpp_test_image(
            width,
            height,
            [16, 124, 16],
            windows::Win32::Graphics::Imaging::GUID_ContainerFormatPng,
        )
        .unwrap()
    }
    #[cfg(not(windows))]
    {
        encode_png_rgba(width, height)
    }
}

fn write_dir_entry(buf: &mut [u8], is_named: bool, id: u32, offset_to_data: u32) {
    let name_or_id = if is_named { id | 0x8000_0000 } else { id };
    buf[0..4].copy_from_slice(&name_or_id.to_le_bytes());
    buf[4..8].copy_from_slice(&offset_to_data.to_le_bytes());
}

fn write_grp_icon_entry(buf: &mut [u8], edge: u8, bytes_len: u32, res_id: u16) {
    buf[0] = edge;
    buf[1] = edge;
    buf[2] = 0;
    buf[3] = 0;
    buf[4..6].copy_from_slice(&1u16.to_le_bytes());
    buf[6..8].copy_from_slice(&32u16.to_le_bytes());
    buf[8..12].copy_from_slice(&bytes_len.to_le_bytes());
    buf[12..14].copy_from_slice(&res_id.to_le_bytes());
}

#[test]
fn encode_downscales_with_lanczos3_preserving_aspect_ratio() {
    let wide = RgbaBuffer::from_pixel(256, 128, [10, 20, 30, 255]);
    let png = encode(wide).unwrap();
    let decoded = decode(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (128, 64));
    assert_eq!(decoded.get_pixel(0, 0), [10, 20, 30, 255]);
}

#[test]
fn bundled_ico_decodes_at_full_resolution() {
    let icon = decode_best_ico(include_bytes!("../../../../ui/icons/raptim.ico")).unwrap();
    assert_eq!(icon.dimensions(), (256, 256));
}

#[test]
fn decode_best_ico_prefers_highest_resolution_and_handles_rgb_png() {
    let small = encode_png_rgba(16, 16);
    let large = encode_png_rgb(256, 256);
    let offset1 = 6 + 2 * 16;
    let offset2 = offset1 + small.len();

    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
    for (edge, len, off) in [(16u8, small.len(), offset1), (0u8, large.len(), offset2)] {
        ico.extend_from_slice(&[edge, edge, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(len as u32).to_le_bytes());
        ico.extend_from_slice(&(off as u32).to_le_bytes());
    }
    ico.extend_from_slice(&small);
    ico.extend_from_slice(&large);

    let decoded = decode_best_ico(&ico).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (256, 256));
    assert_eq!(decoded.get_pixel(0, 0), [16, 124, 16, 255]);
}

#[test]
fn extract_pe_icon_selects_highest_resolution_by_index_and_negative_id() {
    use std::io::Cursor;

    let png16 = encode_png_rgba(16, 16);
    let png256 = encode_png_rgba(256, 256);
    let png48 = encode_png_rgba(48, 48);

    // Layout a minimal PE32+ image with a single `.rsrc` section at RVA 0x2000, file 0x200.
    let rsrc_rva = 0x2000u32;
    let rsrc_file = 0x200u32;
    let mut rsrc = vec![0u8; 0x2000];

    // Directory table at rel 0x000 (root, 2 entries: RT_ICON=3, RT_GROUP_ICON=14)
    // rel 0x030: RT_GROUP_ICON dir (2 entries: ID 1 -> rel 0x060, ID 101 -> rel 0x080)
    // rel 0x060..0x0C0: language dirs + data entries
    rsrc[14..16].copy_from_slice(&2u16.to_le_bytes());
    write_dir_entry(&mut rsrc[16..24], false, 3, 0x8000_0050);
    write_dir_entry(&mut rsrc[24..32], false, 14, 0x8000_0030);

    // RT_GROUP_ICON dir at 0x30 (2 id entries)
    rsrc[0x30 + 14..0x30 + 16].copy_from_slice(&2u16.to_le_bytes());
    write_dir_entry(&mut rsrc[0x40..0x48], false, 1, 0x8000_00A0);
    write_dir_entry(&mut rsrc[0x48..0x50], false, 101, 0x8000_00C0);

    // RT_ICON dir at 0x50 (3 id entries: 1, 2, 3)
    rsrc[0x50 + 14..0x50 + 16].copy_from_slice(&3u16.to_le_bytes());
    write_dir_entry(&mut rsrc[0x60..0x68], false, 1, 0x8000_00E0);
    write_dir_entry(&mut rsrc[0x68..0x70], false, 2, 0x8000_0100);
    write_dir_entry(&mut rsrc[0x70..0x78], false, 3, 0x8000_0120);

    // Language dirs (1 id entry each) pointing directly to 16-byte data leaves.
    for (dir_rel, leaf_rel) in [
        (0x0A0usize, 0x160usize),
        (0x0C0, 0x170),
        (0x0E0, 0x180),
        (0x100, 0x190),
        (0x120, 0x1A0),
    ] {
        rsrc[dir_rel + 14..dir_rel + 16].copy_from_slice(&1u16.to_le_bytes());
        write_dir_entry(
            &mut rsrc[dir_rel + 16..dir_rel + 24],
            false,
            1033,
            leaf_rel as u32,
        );
    }

    // Write payloads starting at rel 0x200 inside .rsrc.
    let mut payload_cursor = 0x200usize;
    let mut push_payload = |rsrc: &mut [u8], leaf_rel: usize, bytes: &[u8]| {
        let end = payload_cursor + bytes.len();
        rsrc[payload_cursor..end].copy_from_slice(bytes);
        rsrc[leaf_rel..leaf_rel + 4]
            .copy_from_slice(&(rsrc_rva + payload_cursor as u32).to_le_bytes());
        rsrc[leaf_rel + 4..leaf_rel + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        payload_cursor = (end + 3) & !3;
    };

    let mut grp0 = vec![0u8; 6 + 2 * 14];
    grp0[2..6].copy_from_slice(&[1, 0, 2, 0]);
    write_grp_icon_entry(&mut grp0[6..20], 16, png16.len() as u32, 1);
    write_grp_icon_entry(&mut grp0[20..34], 0, png256.len() as u32, 2);

    let mut grp1 = vec![0u8; 6 + 14];
    grp1[2..6].copy_from_slice(&[1, 0, 1, 0]);
    write_grp_icon_entry(&mut grp1[6..20], 48, png48.len() as u32, 3);

    push_payload(&mut rsrc, 0x160, &grp0);
    push_payload(&mut rsrc, 0x170, &grp1);
    push_payload(&mut rsrc, 0x180, &png16);
    push_payload(&mut rsrc, 0x190, &png256);
    push_payload(&mut rsrc, 0x1A0, &png48);

    let pe_off = 0x80usize;
    let opt_size = 240u16;
    let section_off = pe_off + 24 + usize::from(opt_size);
    let rsrc_len = payload_cursor;
    let mut pe = vec![0u8; rsrc_file as usize + rsrc_len];
    pe[0..2].copy_from_slice(b"MZ");
    pe[0x3C..0x40].copy_from_slice(&(pe_off as u32).to_le_bytes());
    pe[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
    pe[pe_off + 6..pe_off + 8].copy_from_slice(&1u16.to_le_bytes());
    pe[pe_off + 20..pe_off + 22].copy_from_slice(&opt_size.to_le_bytes());

    let opt_off = pe_off + 24;
    pe[opt_off..opt_off + 2].copy_from_slice(&0x020Bu16.to_le_bytes());
    pe[opt_off + 108..opt_off + 112].copy_from_slice(&16u32.to_le_bytes());
    pe[opt_off + 128..opt_off + 132].copy_from_slice(&rsrc_rva.to_le_bytes());
    pe[opt_off + 132..opt_off + 136].copy_from_slice(&(rsrc_len as u32).to_le_bytes());

    pe[section_off..section_off + 5].copy_from_slice(b".rsrc");
    pe[section_off + 8..section_off + 12].copy_from_slice(&(rsrc_len as u32).to_le_bytes());
    pe[section_off + 12..section_off + 16].copy_from_slice(&rsrc_rva.to_le_bytes());
    pe[section_off + 16..section_off + 20].copy_from_slice(&(rsrc_len as u32).to_le_bytes());
    pe[section_off + 20..section_off + 24].copy_from_slice(&rsrc_file.to_le_bytes());
    pe[rsrc_file as usize..].copy_from_slice(&rsrc[..rsrc_len]);

    let img0 = extract_pe_icon_from_reader(&mut Cursor::new(&pe), 0).unwrap();
    assert_eq!((img0.width(), img0.height()), (256, 256));
    let img1 = extract_pe_icon_from_reader(&mut Cursor::new(&pe), 1).unwrap();
    assert_eq!((img1.width(), img1.height()), (48, 48));
    let img_neg = extract_pe_icon_from_reader(&mut Cursor::new(&pe), -101).unwrap();
    assert_eq!((img_neg.width(), img_neg.height()), (48, 48));
}

#[test]
fn trim_jumbo_corner_padding_crops_small_corner_icon_but_preserves_full_canvas() {
    let mut corner = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
    for y in 0..32 {
        for x in 0..32 {
            corner.put_pixel(x, y, [255, 0, 0, 255]);
        }
    }
    let cropped = trim_jumbo_corner_padding(corner);
    assert_eq!((cropped.width(), cropped.height()), (32, 32));

    let mut full = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
    for y in 16..240 {
        for x in 16..240 {
            full.put_pixel(x, y, [0, 255, 0, 255]);
        }
    }
    let kept = trim_jumbo_corner_padding(full);
    assert_eq!((kept.width(), kept.height()), (256, 256));

    // High-DPI SHIL_JUMBO corner (e.g. 72/96px at 150-200% scaling) trims to 96px.
    let mut dpi_corner = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
    for y in 0..84 {
        for x in 0..84 {
            dpi_corner.put_pixel(x, y, [0, 128, 255, 255]);
        }
    }
    let cropped_dpi = trim_jumbo_corner_padding(dpi_corner);
    assert_eq!((cropped_dpi.width(), cropped_dpi.height()), (96, 96));
}

#[test]
fn legacy_shell_frame_detector_identifies_framed_centered_icon_and_ignores_full_art() {
    let mut framed = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
    // Real Windows 10/11 Explorer 5px translucent outer border around legacy 48px icons (.vbs).
    for (d, alpha) in [38u8, 38, 77, 51, 26].into_iter().enumerate() {
        let d = d as u32;
        for x in d..256 - d {
            framed.put_pixel(x, d, [0, 0, 0, alpha]);
            framed.put_pixel(x, 255 - d, [0, 0, 0, alpha]);
        }
        for y in d..256 - d {
            framed.put_pixel(d, y, [0, 0, 0, alpha]);
            framed.put_pixel(255 - d, y, [0, 0, 0, alpha]);
        }
    }
    for y in 104..152 {
        for x in 108..149 {
            framed.put_pixel(x, y, [0, 128, 128, 255]);
        }
    }
    assert_eq!(legacy_shell_frame_core_side(&framed), Some(48));
    assert!(has_translucent_shell_frame(&framed));
    let cropped = crop_centered_shell_core(&framed, 48);
    assert_eq!((cropped.width(), cropped.height()), (48, 48));
    assert!(cropped.pixels().any(|p| p[3] == 255));

    // 64px re-query that still wraps a 48px icon in a translucent Explorer border is rejected.
    let mut framed_64 = RgbaBuffer::from_pixel(64, 64, [0, 0, 0, 0]);
    for (d, alpha) in [51u8, 40, 24].into_iter().enumerate() {
        let d = d as u32;
        for x in d..64 - d {
            framed_64.put_pixel(x, d, [0, 0, 0, alpha]);
            framed_64.put_pixel(x, 63 - d, [0, 0, 0, alpha]);
        }
        for y in d..64 - d {
            framed_64.put_pixel(d, y, [0, 0, 0, alpha]);
            framed_64.put_pixel(63 - d, y, [0, 0, 0, alpha]);
        }
    }
    for y in 8..56 {
        for x in 12..52 {
            framed_64.put_pixel(x, y, [0, 128, 128, 255]);
        }
    }
    assert!(has_translucent_shell_frame(&framed_64));

    // Native unframed 48px icon touching top/bottom edges is accepted.
    let mut native_48 = RgbaBuffer::from_pixel(48, 48, [0, 0, 0, 0]);
    for y in 0..48 {
        for x in 4..44 {
            native_48.put_pixel(x, y, [0, 128, 128, 255]);
        }
    }
    assert!(!has_translucent_shell_frame(&native_48));

    // High-DPI (e.g. 200%) 10px outer frame around a 72px centered core still detects cleanly.
    let mut hidpi_framed = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
    for d in 0..10u32 {
        let alpha = 72u8.saturating_sub((d as u8) * 5);
        for x in d..256 - d {
            hidpi_framed.put_pixel(x, d, [0, 0, 0, alpha]);
            hidpi_framed.put_pixel(x, 255 - d, [0, 0, 0, alpha]);
        }
        for y in d..256 - d {
            hidpi_framed.put_pixel(d, y, [0, 0, 0, alpha]);
            hidpi_framed.put_pixel(255 - d, y, [0, 0, 0, alpha]);
        }
    }
    for y in 92..164 {
        for x in 92..164 {
            hidpi_framed.put_pixel(x, y, [40, 140, 220, 255]);
        }
    }
    assert_eq!(legacy_shell_frame_core_side(&hidpi_framed), Some(72));

    let mut full = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
    for y in 16..240 {
        for x in 45..212 {
            full.put_pixel(x, y, [240, 240, 240, 255]);
        }
    }
    assert_eq!(legacy_shell_frame_core_side(&full), None);
    assert!(!has_translucent_shell_frame(&full));
}

#[cfg(windows)]
#[test]
fn wic_png_roundtrip_preserves_exact_straight_rgba_and_alpha() {
    let mut src = RgbaBuffer::new(4, 2);
    let samples = [
        [0, 0, 0, 0],
        [255, 10, 200, 1],
        [12, 34, 56, 128],
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [200, 100, 50, 17],
        [255, 255, 255, 255],
    ];
    for (i, px) in samples.into_iter().enumerate() {
        src.put_pixel((i % 4) as u32, (i / 4) as u32, px);
    }
    let png = encode(src.clone()).unwrap();
    assert!(png.starts_with(&PNG_SIGNATURE));
    let decoded = decode(&png).unwrap();
    assert_eq!(decoded, src);
}

#[cfg(windows)]
#[test]
fn wic_decodes_jpeg_and_enforces_pre_decode_limits() {
    use windows::Win32::Graphics::Imaging::GUID_ContainerFormatJpeg;

    let jpeg =
        wic::encode_24bpp_test_image(64, 48, [220, 40, 30], GUID_ContainerFormatJpeg).unwrap();
    let decoded = decode_source_bytes(&jpeg, MAX_SOURCE_EDGE, MAX_SOURCE_ALLOC).unwrap();
    assert_eq!(decoded.dimensions(), (64, 48));
    let px = decoded.get_pixel(32, 24);
    assert!(px[0] > 200 && px[1] < 60 && px[2] < 60 && px[3] == 255);

    // Exceeding `max_edge` or `max_alloc` fails before pixel allocation.
    assert!(decode_source_bytes(&jpeg, 32, MAX_SOURCE_ALLOC).is_none());
    assert!(decode_source_bytes(&jpeg, MAX_SOURCE_EDGE, 1024).is_none());

    // A crafted PNG IHDR claiming 5000x5000 (> MAX_SOURCE_EDGE) is rejected via GetSize()
    // before CopyPixels allocates pixel memory.
    let mut bomb = encode_png_rgba(1, 1);
    bomb[16..20].copy_from_slice(&5000u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&5000u32.to_be_bytes());
    let crc = crc32_ieee(&bomb[12..29]);
    bomb[29..33].copy_from_slice(&crc.to_be_bytes());
    assert!(decode_source_bytes(&bomb, MAX_SOURCE_EDGE, MAX_SOURCE_ALLOC).is_none());

    // Stored icon decode caps dimensions at 256x256.
    let png300 = encode_png_rgba(300, 300);
    assert!(decode(&png300).is_none());
    assert_eq!(
        decode_source_bytes(&png300, MAX_SOURCE_EDGE, MAX_SOURCE_ALLOC)
            .unwrap()
            .dimensions(),
        (300, 300)
    );

    // Extreme aspect ratios and 1x1 resampling stay clean.
    let tiny = RgbaBuffer::from_pixel(1, 1, [42, 84, 126, 200]);
    let up = downscale_for_display(tiny, 32);
    assert_eq!(up.dimensions(), (32, 32));
    assert!(
        up.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [42, 84, 126, 200])
    );
}

#[cfg(windows)]
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(windows)]
#[test]
fn wic_handles_dib_ico_and_sta_com_apartment() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    // Build a 1-frame 2x2 32bpp DIB ICO (bottom-up BGRA + 1-bit AND mask).
    let mut dib = Vec::new();
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&2i32.to_le_bytes()); // biWidth
    dib.extend_from_slice(&4i32.to_le_bytes()); // biHeight (2 * height for XOR + AND)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&0u32.to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&[0u8; 16]); // XPels, YPels, ClrUsed, ClrImportant
    // Bottom row (y=1): two pixels BGRA -> RGBA [10, 20, 30, 255] and [40, 50, 60, 128]
    dib.extend_from_slice(&[30, 20, 10, 255, 60, 50, 40, 128]);
    // Top row (y=0): two pixels BGRA -> RGBA [200, 100, 50, 255] and [0, 0, 0, 0]
    dib.extend_from_slice(&[50, 100, 200, 255, 0, 0, 0, 0]);
    // 1-bit AND mask: 2 rows, each padded to 4 bytes
    dib.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);

    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    ico.extend_from_slice(&[2, 2, 0, 0]);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(dib.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&dib);

    let decoded = decode_best_ico(&ico).unwrap();
    assert_eq!(decoded.dimensions(), (2, 2));
    assert_eq!(decoded.get_pixel(0, 0), [200, 100, 50, 255]);
    assert_eq!(decoded.get_pixel(1, 0), [0, 0, 0, 0]);
    assert_eq!(decoded.get_pixel(0, 1), [10, 20, 30, 255]);
    assert_eq!(decoded.get_pixel(1, 1), [40, 50, 60, 128]);

    // Verify WIC works safely on a thread already initialized as STA (RPC_E_CHANGED_MODE).
    let sta_result = std::thread::spawn(move || {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert!(hr.is_ok(), "STA init failed: {hr:?}");
        let img = decode_best_ico(&ico).expect("decode ICO on STA thread");
        let png = encode(img).expect("encode PNG on STA thread");
        let roundtrip = decode(&png).expect("decode PNG on STA thread");
        unsafe { CoUninitialize() };
        roundtrip.dimensions()
    })
    .join()
    .unwrap();
    assert_eq!(sta_result, (2, 2));
}

#[cfg(windows)]
#[test]
fn from_file_handles_png_jpeg_ico_and_rejects_oversized_files() {
    use windows::Win32::Graphics::Imaging::GUID_ContainerFormatJpeg;

    let dir = tempfile::tempdir().unwrap();
    let png_path = dir.path().join("sample.png");
    let jpg_path = dir.path().join("sample.jpg");
    let ico_path = dir.path().join("sample.ico");

    std::fs::write(&png_path, encode_png_rgba(200, 100)).unwrap();
    std::fs::write(
        &jpg_path,
        wic::encode_24bpp_test_image(200, 100, [10, 80, 190], GUID_ContainerFormatJpeg).unwrap(),
    )
    .unwrap();
    std::fs::write(&ico_path, include_bytes!("../../../../ui/icons/raptim.ico")).unwrap();

    let from_png = decode(&from_file(&png_path).unwrap()).unwrap();
    assert_eq!(from_png.dimensions(), (128, 64));

    let from_jpg = decode(&from_file(&jpg_path).unwrap()).unwrap();
    assert_eq!(from_jpg.dimensions(), (128, 64));

    let from_ico = decode(&from_file(&ico_path).unwrap()).unwrap();
    assert_eq!(from_ico.dimensions(), (128, 128));

    // Multi-frame ICO without `.ico` extension still selects largest frame via WIC decoder.
    let renamed_ico = dir.path().join("sample.dat");
    std::fs::write(
        &renamed_ico,
        include_bytes!("../../../../ui/icons/raptim.ico"),
    )
    .unwrap();
    let from_renamed = decode(&from_file(&renamed_ico).unwrap()).unwrap();
    assert_eq!(from_renamed.dimensions(), (128, 128));

    // Files larger than MAX_SOURCE_BYTES (16 MiB) are rejected before reading pixels.
    let huge_path = dir.path().join("huge.png");
    let huge_file = std::fs::File::create(&huge_path).unwrap();
    huge_file.set_len(MAX_SOURCE_BYTES + 1).unwrap();
    drop(huge_file);
    assert!(matches!(from_file(&huge_path), Err(Error::Invalid(_))));
}

#[cfg(windows)]
#[test]
fn shell32_pe_icon_extracts_via_mun_fallback() {
    let shell32 = Path::new(r"C:\Windows\System32\shell32.dll");
    if shell32.is_file() {
        let icon = extract_pe_icon(shell32, 0).expect("shell32.dll should resolve via .mun");
        assert!(icon.width() >= 32 && icon.height() >= 32);
        let previews = list_pe_icon_previews(shell32, 32, 16).unwrap();
        assert!(!previews.is_empty());
    }
}

#[test]
fn bgra_resample_matches_rgba_resample_bit_for_bit() {
    let mut rgba = RgbaBuffer::new(96, 64);
    let mut bgra = Vec::with_capacity(96 * 64 * 4);
    for y in 0..64u32 {
        for x in 0..96u32 {
            let r = ((x * 5 + y * 3) & 0xFF) as u8;
            let g = ((x * 2 + y * 7) & 0xFF) as u8;
            let b = ((x * 11 + y) & 0xFF) as u8;
            let a = if (x + y) % 5 == 0 {
                0
            } else if (x + y) % 3 == 0 {
                143
            } else {
                255
            };
            rgba.put_pixel(x, y, [r, g, b, a]);
            bgra.extend_from_slice(&[b, g, r, a]);
        }
    }
    let mut scratch = resample::ResampleScratch::default();
    for (dst_w, dst_h, filter) in [
        (48, 32, resample::ResampleFilter::CatmullRom),
        (37, 25, resample::ResampleFilter::Lanczos3),
        (43, 29, resample::ResampleFilter::Lanczos3),
    ] {
        let from_rgba = resample::resample_premultiplied_rgba(&rgba, dst_w, dst_h, filter);
        let from_bgra = resample::resample_premultiplied_raw(
            &bgra,
            96,
            64,
            true,
            dst_w,
            dst_h,
            filter,
            &mut scratch,
        );
        assert_eq!(from_bgra, from_rgba, "{dst_w}x{dst_h} {filter:?}");
    }
}

#[test]
fn idle_workers_exit_after_timeout_and_respawn_cleanly_on_next_request() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut cache = Cache::new(move || {
        let _ = tx.send(());
    });
    cache.set_target_edge(48);
    cache.idle_timeout = std::time::Duration::from_millis(60);
    let png = encode_png_rgba(64, 64);
    let key = fingerprint(&png);
    let keys = std::collections::HashMap::from([(
        11,
        IconKey {
            fingerprint: key,
            index: 0,
        },
    )]);
    let visible = std::collections::HashSet::from([11]);

    cache.request_owned(11, key, png.clone());
    rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let changed = cache.drain(&keys, &visible);
    assert_eq!(changed, [11]);

    // Wait for all workers to time out and release their scratch buffers & handles.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let live = cache.queue.0.lock().unwrap().live_workers;
        if live == 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "workers did not exit after idle timeout (live={live})"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
    }

    // A subsequent request must reap exited handles and respawn workers cleanly.
    let png2 = encode_png_rgba(48, 48);
    let key2 = fingerprint(&png2);
    let keys2 = std::collections::HashMap::from([(
        12,
        IconKey {
            fingerprint: key2,
            index: 0,
        },
    )]);
    let visible2 = std::collections::HashSet::from([12]);
    cache.request_owned(12, key2, png2);
    rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let changed2 = cache.drain(&keys2, &visible2);
    assert_eq!(changed2, [12]);
    assert_eq!(cache.get(12).0.dimensions(), (48, 48));
}

#[test]
fn translucent_ring_buffer_resample_handles_odd_widths_and_large_downscale() {
    // 256x256 rounded translucent icon -> odd widths (not divisible by 4) exercises
    // both the 4-pixel SSE2 unpremul path, scalar tail, and ring-buffer wraparound.
    let mut img = RgbaBuffer::new(256, 256);
    for y in 0..256u32 {
        for x in 0..256u32 {
            let dx = x as f32 - 127.5;
            let dy = y as f32 - 127.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let a = if dist < 90.0 {
                255
            } else if dist < 115.0 {
                (((115.0 - dist) / 25.0) * 255.0).round().clamp(0.0, 255.0) as u8
            } else {
                0
            };
            let r = ((x * 3 + y) & 0xFF) as u8;
            let g = ((x + y * 5) & 0xFF) as u8;
            let b = ((x * 7 + y * 2) & 0xFF) as u8;
            img.put_pixel(x, y, [r, g, b, a]);
        }
    }
    let out =
        resample::resample_premultiplied_rgba(&img, 37, 37, resample::ResampleFilter::Lanczos3);
    assert_eq!(out.dimensions(), (37, 37));
    // Corners must remain transparent, center must remain opaque, ring must have anti-aliased alpha.
    assert_eq!(out.get_pixel(0, 0), [0, 0, 0, 0]);
    assert_eq!(out.get_pixel(36, 36), [0, 0, 0, 0]);
    assert_eq!(out.get_pixel(18, 18)[3], 255);
    assert!(out.pixels().any(|p| p[3] > 0 && p[3] < 255));
}
