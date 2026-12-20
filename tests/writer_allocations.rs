//! Encoding borrowed statements into a warm buffer allocates nothing.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    num::NonZeroUsize,
};

use rdf_line_codec::{
    GraphView, IriView, LineEncoder, LiteralView, ObjectView, QuadView, RdfVersion, SubjectView,
    TripleView,
};

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: every call delegates to `System` with the caller's layout.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.set(ALLOCATIONS.get() + 1);
        // SAFETY: forwarded unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn a_warm_buffer_needs_no_allocation() {
    let encoder = LineEncoder::new(RdfVersion::V12, NonZeroUsize::MAX, 0);
    let mut lines = Vec::with_capacity(4096);
    let before = ALLOCATIONS.get();
    for lexical in ["plain", "with \"quotes\"\n", ""] {
        let iri = |text| IriView::parse(text).unwrap();
        let datatype = iri("http://www.w3.org/2001/XMLSchema#token");
        let literal = LiteralView::typed(lexical, datatype).unwrap();
        let triple = TripleView::new(
            SubjectView::Iri(iri("urn:s")),
            iri("urn:p"),
            ObjectView::Literal(literal),
        );
        encoder
            .encode_nquad(
                QuadView::new(triple, GraphView::Iri(iri("urn:g"))),
                &mut lines,
            )
            .unwrap();
    }
    assert_eq!(ALLOCATIONS.get(), before);
    assert_eq!(lines.iter().filter(|&&byte| byte == b'\n').count(), 3);
}
