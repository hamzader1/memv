#![allow(dead_code, unused_variables, unused_imports)]
pub mod buffer;
pub mod error;
pub mod sys;
pub use buffer::*;
pub(crate) use error::Result;
pub use sys::unix::page_size;

#[cfg(test)]
mod tests {
    use crate::error::Error;
    use crate::sys::{align_up, align_up_unchecked};
    use crate::{Reader, Writer, page_size};

    fn assert_full(err: Error, remaining: usize, requested: usize) {
        match err {
            Error::Full {
                remaining: got_remaining,
                requested: got_requested,
            } => {
                assert_eq!(got_remaining, remaining, "remaining");
                assert_eq!(got_requested, requested, "requested");
            }
            other => panic!("expected Error::Full, got {other:?}"),
        }
    }

    #[test]
    fn page_size_is_a_power_of_two_and_stable() {
        let ps = page_size();
        assert!(ps > 0);
        assert!(ps.is_power_of_two());
        assert_eq!(ps, page_size(), "cached page size must not change");
    }

    #[test]
    fn align_up_rounds_up_to_alignment() {
        assert_eq!(align_up(0, 4096).unwrap(), 0);
        assert_eq!(align_up(1, 4096).unwrap(), 4096);
        assert_eq!(align_up(4095, 4096).unwrap(), 4096);
        assert_eq!(align_up(4096, 4096).unwrap(), 4096);
        assert_eq!(align_up(4097, 4096).unwrap(), 8192);
        assert_eq!(align_up(5000, 4096).unwrap(), 8192);
        assert_eq!(align_up(usize::MAX, 1).unwrap(), usize::MAX);
    }

    #[test]
    fn align_up_rejects_bad_alignment_and_overflow() {
        for align in [0usize, 3, 6, 100] {
            assert!(
                matches!(align_up(16, align), Err(Error::InvalidAlignment)),
                "align {align} must be rejected"
            );
        }
        assert!(matches!(
            align_up(usize::MAX, 4096),
            Err(Error::InvalidAlignment)
        ));
    }

    #[test]
    fn align_up_unchecked_rounds_up() {
        assert_eq!(align_up_unchecked(0, 4096), 0);
        assert_eq!(align_up_unchecked(1, 4096), 4096);
        assert_eq!(align_up_unchecked(4096, 4096), 4096);
        assert_eq!(align_up_unchecked(4097, 4096), 8192);
    }

    #[test]
    fn zero_capacity_writer_is_rejected() {
        assert!(Writer::anon(0).is_err());
    }

    #[test]
    fn fresh_writer_reader_is_empty() {
        let mut writer = Writer::anon(64).unwrap();
        let reader = writer.reader();
        assert_eq!(reader.len(), 0);
        assert!(reader.is_empty());
        assert_eq!(reader.as_slice(), b"");
    }

    #[test]
    fn append_publishes_immediately_and_returns_range() {
        let mut writer = Writer::anon(64).unwrap();
        assert_eq!(writer.append(b"hello").unwrap(), 0..5);
        let reader = writer.reader();
        assert_eq!(reader.len(), 5);
        assert!(!reader.is_empty());
        assert_eq!(reader.as_slice(), b"hello");
    }

    #[test]
    fn successive_appends_are_contiguous() {
        let mut writer = Writer::anon(64).unwrap();
        assert_eq!(writer.append(b"a").unwrap(), 0..1);
        assert_eq!(writer.append(b"bc").unwrap(), 1..3);
        assert_eq!(writer.append(b"").unwrap(), 3..3);
        assert_eq!(writer.append(b"def").unwrap(), 3..6);
        assert_eq!(writer.reader().as_slice(), b"abcdef");
        assert_eq!(writer.reader().len(), 6);
    }

    #[test]
    fn append_empty_slice_is_a_noop_at_tail() {
        let mut writer = Writer::anon(16).unwrap();
        writer.append(b"ab").unwrap();
        let reader = writer.reader();
        assert_eq!(writer.append(b"").unwrap(), 2..2);
        assert_eq!(reader.len(), 2);
        assert_eq!(reader.as_slice(), b"ab");
    }

    #[test]
    fn append_exactly_to_user_capacity_then_full() {
        // 25 is not a page multiple: the limit is the user's 25,
        // not the page-aligned mapping length.
        let mut writer = Writer::anon(25).unwrap();
        assert_eq!(writer.append(&[7u8; 25]).unwrap(), 0..25);
        assert_eq!(writer.reader().len(), 25);
        assert_full(writer.append(&[7u8; 1]).unwrap_err(), 0, 1);
        assert_eq!(writer.reader().as_slice(), &[7u8; 25][..]);
    }

    #[test]
    fn oversized_append_fails_and_publishes_nothing() {
        let mut writer = Writer::anon(5000).unwrap();
        let reader = writer.reader();
        assert_full(writer.append(&vec![0u8; 5001]).unwrap_err(), 5000, 5001);
        assert!(reader.is_empty());
        // The failed append changed nothing: a fitting append still works.
        assert_eq!(writer.append(&vec![0u8; 5000]).unwrap(), 0..5000);
        assert_eq!(reader.len(), 5000);
    }

    #[test]
    fn spare_exposes_unpublished_tail_at_exact_length() {
        let mut writer = Writer::anon(16).unwrap();
        writer.append(b"hi").unwrap();
        let reader = writer.reader();
        {
            let spare = writer.spare(3).unwrap();
            assert_eq!(spare.len(), 3);
            spare.copy_from_slice(b"XYZ");
            // Written but not published: readers still see only "hi".
            assert_eq!(reader.as_slice(), b"hi");
        }
        writer.publish(3).unwrap();
        assert_eq!(reader.as_slice(), b"hiXYZ");
    }

    #[test]
    fn spare_then_publish_makes_bytes_visible() {
        let mut writer = Writer::anon(25).unwrap();
        let data = b"Hello, World, Rust";
        writer.append(data).unwrap();
        let reader = writer.reader();
        assert_eq!(reader.as_slice(), data);
        writer.spare(7).unwrap().copy_from_slice(b"1234567");
        writer.publish(7).unwrap();
        assert_eq!(reader.as_slice(), b"Hello, World, Rust1234567");
    }

    #[test]
    fn unpublished_spare_bytes_are_overwritten_by_next_append() {
        let mut writer = Writer::anon(16).unwrap();
        writer.append(b"hi").unwrap();
        writer.spare(3).unwrap().copy_from_slice(b"XYZ");
        // Never published, so the next append reuses the same tail.
        assert_eq!(writer.append(b"ab").unwrap(), 2..4);
        assert_eq!(writer.reader().as_slice(), b"hiab");
    }

    #[test]
    fn publish_zero_is_noop_and_publish_beyond_remaining_fails() {
        let mut writer = Writer::anon(10).unwrap();
        let reader = writer.reader();
        assert_eq!(writer.spare(0).unwrap().len(), 0);
        writer.publish(0).unwrap();
        assert!(reader.is_empty());

        writer.append(b"hi").unwrap();
        writer.spare(3).unwrap().copy_from_slice(b"XYZ");
        assert_full(writer.publish(9).unwrap_err(), 8, 9);
        // A failed publish must not partially publish.
        assert_eq!(reader.as_slice(), b"hi");

        writer.publish(3).unwrap();
        assert_eq!(reader.as_slice(), b"hiXYZ");
    }

    #[test]
    fn failed_spare_reports_full_and_preserves_state() {
        let mut writer = Writer::anon(10).unwrap();
        writer.append(b"hi").unwrap();
        let reader = writer.reader();
        assert_full(writer.spare(9).unwrap_err(), 8, 9);
        assert_eq!(reader.as_slice(), b"hi");
        // A fitting spare still works afterwards.
        writer.spare(3).unwrap().copy_from_slice(b"XYZ");
        writer.publish(3).unwrap();
        assert_eq!(reader.as_slice(), b"hiXYZ");
    }

    #[test]
    fn published_bytes_do_not_move_as_writer_grows() {
        let mut writer = Writer::anon(16 << 20).unwrap();
        let reader = writer.reader();
        writer.append(b"hello").unwrap();
        let first = reader.as_slice();
        let first_ptr = first.as_ptr();
        writer.append(&vec![0u8; 1 << 20]).unwrap();
        assert_eq!(first, b"hello");
        assert_eq!(first_ptr, reader.as_slice().as_ptr());
        assert_eq!(reader.len(), 5 + (1 << 20));
    }

    #[test]
    fn reader_created_before_append_sees_later_bytes() {
        let mut writer = Writer::anon(20).unwrap();
        let reader = writer.reader();
        assert!(reader.is_empty());
        writer.append(b"here is a writer").unwrap();
        assert_eq!(reader.len(), 16);
        assert_eq!(reader.as_slice(), b"here is a writer");
    }

    #[test]
    fn reader_outlives_writer() {
        let reader = {
            let mut writer = Writer::anon(64).unwrap();
            writer.append(b"data").unwrap();
            writer.reader()
            // writer dropped here; the reader keeps the mapping alive
        };
        assert_eq!(reader.as_slice(), b"data");
        assert_eq!(reader.len(), 4);
    }

    #[test]
    fn multiple_readers_see_same_bytes() {
        let mut writer = Writer::anon(64).unwrap();
        writer.append(b"ab").unwrap();
        let r1 = writer.reader();
        let r2 = writer.reader();
        writer.append(b"cd").unwrap();
        assert_eq!(r1.as_slice(), b"abcd");
        assert_eq!(r2.as_slice(), b"abcd");
        assert_eq!(r1.len(), r2.len());
    }

    #[test]
    fn append_preserves_binary_zero_and_non_utf8_bytes() {
        let mut writer = Writer::anon(64).unwrap();
        let data: [u8; 6] = [0, 255, 0, 1, 10, 13];
        writer.append(&data).unwrap();
        assert_eq!(writer.reader().as_slice(), &data[..]);
    }

    #[test]
    fn large_append_spanning_many_pages_is_intact() {
        let mut writer = Writer::anon(1 << 20).unwrap();
        let payload = vec![0xABu8; 100_000];
        assert_eq!(writer.append(&payload).unwrap(), 0..100_000);
        let reader = writer.reader();
        assert_eq!(reader.len(), 100_000);
        assert_eq!(reader.as_slice(), payload.as_slice());
    }

    #[test]
    fn append_from_own_reader_slice_copies_existing_bytes() {
        let mut writer = Writer::anon(64).unwrap();
        writer.append(b"ab").unwrap();
        let reader = writer.reader();
        writer.append(reader.as_slice()).unwrap();
        assert_eq!(writer.reader().as_slice(), b"abab");
    }

    #[test]
    fn error_display_messages() {
        assert_eq!(
            Error::Full {
                remaining: 3,
                requested: 16
            }
            .to_string(),
            "buffer full: requested 16 bytes, only 3 remaining"
        );
        assert_eq!(
            Error::InvalidAlignment.to_string(),
            "invalid memory alignment"
        );
        let io = Error::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "boom",
        ));
        assert_eq!(io.to_string(), "boom");
    }

    #[test]
    fn writer_reader_send_sync_bounds() {
        fn assert_send<T: Send>() {}
        fn assert_sync<T: Sync>() {}
        assert_send::<Writer>();
        assert_send::<Reader>();
        assert_sync::<Reader>();
    }

    #[test]
    fn reader_thread_observes_publication() {
        let mut writer = Writer::anon(4096).unwrap();
        let reader = writer.reader();
        std::thread::scope(|scope| {
            let reader_ref = &reader;
            let handle = scope.spawn(|| {
                for _ in 0..1_000_000 {
                    if reader_ref.len() == 5 {
                        return reader_ref.len();
                    }
                    std::hint::spin_loop();
                }
                reader_ref.len()
            });
            writer.append(b"hello").unwrap();
            assert_eq!(handle.join().unwrap(), 5);
        });
        assert_eq!(reader.as_slice(), b"hello");
    }

    #[test]
    fn anon_creation_with_unaligned_lengths_succeeds() {
        assert!(Writer::anon(1).is_ok());
        assert!(Writer::anon(25).is_ok());
        assert!(Writer::anon(page_size() + 1).is_ok());
    }

    #[test]
    fn append_crossing_page_boundary_commits_new_page() {
        let ps = page_size();
        let mut writer = Writer::anon(ps + 1).unwrap();
        assert_eq!(writer.append(&vec![0x11u8; ps]).unwrap(), 0..ps);
        assert_eq!(writer.append(&[0x22u8; 1]).unwrap(), ps..ps + 1);
        let reader = writer.reader();
        assert_eq!(reader.len(), ps + 1);
        assert!(reader.as_slice()[..ps].iter().all(|&b| b == 0x11));
        assert_eq!(reader.as_slice()[ps], 0x22);
        assert_full(writer.append(&[0x33u8; 1]).unwrap_err(), 0, 1);
    }

    #[test]
    fn spare_crossing_page_boundary_commits_new_page() {
        let ps = page_size();
        let mut writer = Writer::anon(ps + 10).unwrap();
        writer.append(&vec![0xAAu8; ps]).unwrap();
        let reader = writer.reader();
        writer.spare(10).unwrap().copy_from_slice(&[0xBBu8; 10]);
        assert_eq!(reader.len(), ps, "unpublished spare stays invisible");
        writer.publish(10).unwrap();
        assert_eq!(reader.len(), ps + 10);
        assert!(reader.as_slice()[ps..].iter().all(|&b| b == 0xBB));
    }

    #[test]
    fn many_small_appends_grow_page_by_page_and_stay_intact() {
        let ps = page_size();
        let total = 2 * ps + 3;
        let mut writer = Writer::anon(total).unwrap();
        let mut expected = Vec::with_capacity(total);
        for i in 0..total {
            let byte = (i % 251) as u8;
            assert_eq!(writer.append(&[byte]).unwrap(), i..i + 1);
            expected.push(byte);
        }
        assert_eq!(writer.reader().len(), total);
        assert_eq!(writer.reader().as_slice(), expected.as_slice());
    }

    #[test]
    fn growth_across_pages_does_not_move_published_bytes() {
        let ps = page_size();
        let mut writer = Writer::anon(4 * ps).unwrap();
        let reader = writer.reader();
        writer.append(b"hello").unwrap();
        let first = reader.as_slice();
        let first_ptr = first.as_ptr();
        writer.append(&vec![0u8; ps + 1]).unwrap();
        writer.append(&[9u8; 7]).unwrap();
        assert_eq!(first, b"hello");
        assert_eq!(first_ptr, reader.as_slice().as_ptr());
    }

    #[test]
    fn failed_append_neither_commits_nor_publishes() {
        let ps = page_size();
        let mut writer = Writer::anon(ps + 5).unwrap();
        writer.append(&vec![0x44u8; ps]).unwrap();
        let reader = writer.reader();
        assert_full(writer.append(&[0x55u8; 6]).unwrap_err(), 5, 6);
        assert_eq!(reader.len(), ps, "failed append must publish nothing");
        assert_eq!(writer.append(&[0x55u8; 5]).unwrap(), ps..ps + 5);
        assert_eq!(reader.len(), ps + 5);
    }

    #[test]
    fn empty_append_and_spare_zero_on_fresh_writer_publish_nothing() {
        let mut writer = Writer::anon(64).unwrap();
        let reader = writer.reader();
        assert_eq!(writer.spare(0).unwrap().len(), 0);
        assert_eq!(writer.append(b"").unwrap(), 0..0);
        writer.publish(0).unwrap();
        assert!(reader.is_empty());
        writer.append(b"ok").unwrap();
        assert_eq!(reader.as_slice(), b"ok");
    }
}
