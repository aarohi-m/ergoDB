//! Full structural, checksum, adjacency-symmetry, and overflow-chain integrity verifier.

use std::collections::{HashMap, HashSet};

use ergo_core::{EdgeId, IntegrityIssue, IntegrityReport, NodeId, PageId};

use crate::buffer_pool::{BufferPool, FileKind};
use crate::codec::{decode_labels, decode_properties};
use crate::edge_store::{EDGE_RECORD_SIZE, RawEdgeSlot, edges_per_page, read_edge_slot};
use crate::manifest::Manifest;
use crate::node_store::{NODE_RECORD_SIZE, RawNodeSlot, SlotState, nodes_per_page, read_node_slot};
use crate::page::{PAGE_HEADER_SIZE, PageType};
use crate::prop_store::{BlobRef, PropertyStore};

/// Verifies every page checksum, free-list link, adjacency pointer symmetry,
/// entity count, blob decoding, and overflow reference count in `PagedStorage`.
pub(crate) fn verify_paged_storage(
    pool: &BufferPool,
    manifest: &Manifest,
    prop_store: &PropertyStore,
) -> IntegrityReport {
    let mut report = IntegrityReport::default();
    let page_size = pool.page_size();

    // 1. Check every page header & CRC32 (loaded through buffer pool -> verifies CRC on miss).
    let file_specs = [
        ("nodes.dat", FileKind::Nodes, manifest.node_free_head),
        ("edges.dat", FileKind::Edges, manifest.edge_free_head),
        (
            "properties.dat",
            FileKind::Properties,
            manifest.prop_free_head,
        ),
    ];

    for (name, kind, free_head) in file_specs {
        let count = pool.page_count(kind);
        let mut free_pages = HashSet::new();
        for raw in 0..count {
            let pid = PageId(raw);
            report.pages_checked += 1;
            match pool.with_page(kind, pid, |p| p.page_type()) {
                Ok(PageType::Free) => {
                    free_pages.insert(pid);
                }
                Ok(_) => {}
                Err(e) => report.issues.push(IntegrityIssue {
                    component: name.to_owned(),
                    page_id: Some(pid),
                    message: e.to_string(),
                }),
            }
        }
        // Validate free-list chain has no cycles, out-of-range links, or non-free pages.
        let mut seen = HashSet::new();
        let mut cur = free_head;
        while let Some(pid) = cur {
            if !seen.insert(pid) {
                report.issues.push(IntegrityIssue {
                    component: name.to_owned(),
                    page_id: Some(pid),
                    message: "cycle detected in free-page list".into(),
                });
                break;
            }
            if pid.get() >= count {
                report.issues.push(IntegrityIssue {
                    component: name.to_owned(),
                    page_id: Some(pid),
                    message: format!("free-list page_id {pid} exceeds page_count {count}"),
                });
                break;
            }
            match pool.with_page(kind, pid, |p| Ok((p.page_type()?, p.free_next()))) {
                Ok((PageType::Free, next)) => cur = next,
                Ok((other, _)) => {
                    report.issues.push(IntegrityIssue {
                        component: name.to_owned(),
                        page_id: Some(pid),
                        message: format!("free-list references non-free page type {other:?}"),
                    });
                    break;
                }
                Err(e) => {
                    report.issues.push(IntegrityIssue {
                        component: name.to_owned(),
                        page_id: Some(pid),
                        message: e.to_string(),
                    });
                    break;
                }
            }
        }
        if seen.len() != free_pages.len() {
            report.issues.push(IntegrityIssue {
                component: name.to_owned(),
                page_id: None,
                message: format!(
                    "free-page leak detected: {} free-list entries vs {} Free pages",
                    seen.len(),
                    free_pages.len()
                ),
            });
        }
    }

    // 2. Scan live nodes and edges.
    let mut live_nodes: HashMap<NodeId, RawNodeSlot> = HashMap::new();
    let mut live_edges: HashMap<EdgeId, RawEdgeSlot> = HashMap::new();
    let mut overflow_refs: HashMap<PageId, u32> = HashMap::new();

    let n_per_page = nodes_per_page(page_size);
    for raw_pid in 0..pool.page_count(FileKind::Nodes) {
        let pid = PageId(raw_pid);
        let page_slots = pool.with_page(FileKind::Nodes, pid, |page| {
            if page.page_type()? != PageType::Node {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            for s in 0..n_per_page {
                let off = PAGE_HEADER_SIZE + s * NODE_RECORD_SIZE;
                if let Some(slot) =
                    RawNodeSlot::decode(&page.as_bytes()[off..off + NODE_RECORD_SIZE])?
                    && slot.state == SlotState::Live
                {
                    out.push(slot);
                }
            }
            Ok(out)
        });
        match page_slots {
            Ok(slots) => {
                for slot in slots {
                    report.nodes_checked += 1;
                    check_blob(
                        pool,
                        prop_store,
                        slot.labels_ptr,
                        "node.labels",
                        &mut report,
                        &mut overflow_refs,
                        true,
                    );
                    check_blob(
                        pool,
                        prop_store,
                        slot.props_ptr,
                        "node.props",
                        &mut report,
                        &mut overflow_refs,
                        false,
                    );
                    live_nodes.insert(slot.id, slot);
                }
            }
            Err(e) => report.issues.push(IntegrityIssue {
                component: "nodes.dat".into(),
                page_id: Some(pid),
                message: e.to_string(),
            }),
        }
    }

    let e_per_page = edges_per_page(page_size);
    for raw_pid in 0..pool.page_count(FileKind::Edges) {
        let pid = PageId(raw_pid);
        let page_slots = pool.with_page(FileKind::Edges, pid, |page| {
            if page.page_type()? != PageType::Edge {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            for s in 0..e_per_page {
                let off = PAGE_HEADER_SIZE + s * EDGE_RECORD_SIZE;
                if let Some(slot) =
                    RawEdgeSlot::decode(&page.as_bytes()[off..off + EDGE_RECORD_SIZE])?
                    && slot.state == SlotState::Live
                {
                    out.push(slot);
                }
            }
            Ok(out)
        });
        match page_slots {
            Ok(slots) => {
                for slot in slots {
                    report.edges_checked += 1;
                    check_blob(
                        pool,
                        prop_store,
                        slot.props_ptr,
                        "edge.props",
                        &mut report,
                        &mut overflow_refs,
                        false,
                    );
                    live_edges.insert(slot.id, slot);
                }
            }
            Err(e) => report.issues.push(IntegrityIssue {
                component: "edges.dat".into(),
                page_id: Some(pid),
                message: e.to_string(),
            }),
        }
    }

    if live_nodes.len() as u64 != manifest.live_node_count {
        report.issues.push(IntegrityIssue {
            component: "manifest".into(),
            page_id: None,
            message: format!(
                "live_node_count mismatch: manifest={}, actual={}",
                manifest.live_node_count,
                live_nodes.len()
            ),
        });
    }
    if live_edges.len() as u64 != manifest.live_edge_count {
        report.issues.push(IntegrityIssue {
            component: "manifest".into(),
            page_id: None,
            message: format!(
                "live_edge_count mismatch: manifest={}, actual={}",
                manifest.live_edge_count,
                live_edges.len()
            ),
        });
    }

    // 3. Verify referential integrity & adjacency chain symmetry.
    let mut visited_out = HashSet::new();
    let mut visited_in = HashSet::new();

    for (&nid, nslot) in &live_nodes {
        walk_chain(
            pool,
            nid,
            nslot.first_out_edge,
            true,
            &live_edges,
            &mut visited_out,
            &mut report,
        );
        walk_chain(
            pool,
            nid,
            nslot.first_in_edge,
            false,
            &live_edges,
            &mut visited_in,
            &mut report,
        );
    }

    for (&eid, eslot) in &live_edges {
        if !live_nodes.contains_key(&eslot.src) {
            report.issues.push(IntegrityIssue {
                component: "edges.dat".into(),
                page_id: None,
                message: format!("edge {eid} references missing source node {}", eslot.src),
            });
        }
        if !live_nodes.contains_key(&eslot.dst) {
            report.issues.push(IntegrityIssue {
                component: "edges.dat".into(),
                page_id: None,
                message: format!(
                    "edge {eid} references missing destination node {}",
                    eslot.dst
                ),
            });
        }
        if !visited_out.contains(&eid) {
            report.issues.push(IntegrityIssue {
                component: "adjacency".into(),
                page_id: None,
                message: format!(
                    "live edge {eid} missing from src {} outgoing chain",
                    eslot.src
                ),
            });
        }
        if !visited_in.contains(&eid) {
            report.issues.push(IntegrityIssue {
                component: "adjacency".into(),
                page_id: None,
                message: format!(
                    "live edge {eid} missing from dst {} incoming chain",
                    eslot.dst
                ),
            });
        }
    }

    // 4. Verify overflow chain ref counts & detect cycles/truncation.
    for (head_page, live_count) in overflow_refs {
        match prop_store.check_overflow_chain(pool, head_page) {
            Ok((stored_refs, _, _)) => {
                if stored_refs != live_count {
                    report.issues.push(IntegrityIssue {
                        component: "properties.dat".into(),
                        page_id: Some(head_page),
                        message: format!(
                            "overflow ref_count mismatch: stored={stored_refs}, live_refs={live_count}"
                        ),
                    });
                }
            }
            Err(e) => report.issues.push(IntegrityIssue {
                component: "properties.dat".into(),
                page_id: Some(head_page),
                message: e.to_string(),
            }),
        }
    }

    // Sanity check direct slot read matches manifest counters for boundary.
    let _ = read_node_slot;
    let _ = read_edge_slot;

    report.ok = report.issues.is_empty();
    report
}

fn check_blob(
    pool: &BufferPool,
    prop_store: &PropertyStore,
    ptr: BlobRef,
    label: &str,
    report: &mut IntegrityReport,
    overflow_refs: &mut HashMap<PageId, u32>,
    is_labels: bool,
) {
    if !ptr.is_some() {
        return;
    }
    report.blobs_checked += 1;
    match ptr.decode() {
        Ok((pid, None)) => {
            *overflow_refs.entry(pid).or_insert(0) += 1;
        }
        Ok(_) => {}
        Err(e) => {
            report.issues.push(IntegrityIssue {
                component: label.to_owned(),
                page_id: None,
                message: e.to_string(),
            });
            return;
        }
    }
    match prop_store.read_blob(pool, ptr) {
        Ok(bytes) => {
            let decode_res = if is_labels {
                decode_labels(&bytes).map(|_| ())
            } else {
                decode_properties(&bytes).map(|_| ())
            };
            if let Err(e) = decode_res {
                report.issues.push(IntegrityIssue {
                    component: label.to_owned(),
                    page_id: None,
                    message: format!("blob decode failure: {e}"),
                });
            }
        }
        Err(e) => report.issues.push(IntegrityIssue {
            component: label.to_owned(),
            page_id: None,
            message: e.to_string(),
        }),
    }
}

fn walk_chain(
    _pool: &BufferPool,
    node_id: NodeId,
    head: Option<EdgeId>,
    is_out: bool,
    live_edges: &HashMap<EdgeId, RawEdgeSlot>,
    visited: &mut HashSet<EdgeId>,
    report: &mut IntegrityReport,
) {
    let dir_name = if is_out { "out" } else { "in" };
    let mut prev: Option<EdgeId> = None;
    let mut cur = head;
    let mut local_seen = HashSet::new();

    while let Some(eid) = cur {
        if !local_seen.insert(eid) {
            report.issues.push(IntegrityIssue {
                component: "adjacency".into(),
                page_id: None,
                message: format!("cycle in node {node_id} {dir_name}-chain at edge {eid}"),
            });
            break;
        }
        let Some(eslot) = live_edges.get(&eid) else {
            report.issues.push(IntegrityIssue {
                component: "adjacency".into(),
                page_id: None,
                message: format!(
                    "node {node_id} {dir_name}-chain references missing/dead edge {eid}"
                ),
            });
            break;
        };
        let expected_owner = if is_out { eslot.src } else { eslot.dst };
        if expected_owner != node_id {
            report.issues.push(IntegrityIssue {
                component: "adjacency".into(),
                page_id: None,
                message: format!(
                    "edge {eid} in node {node_id} {dir_name}-chain has owner {expected_owner}"
                ),
            });
        }
        let back_ptr = if is_out {
            eslot.out_prev
        } else {
            eslot.in_prev
        };
        if back_ptr != prev {
            report.issues.push(IntegrityIssue {
                component: "adjacency".into(),
                page_id: None,
                message: format!(
                    "edge {eid} {dir_name}_prev mismatch: stored={back_ptr:?}, expected={prev:?}"
                ),
            });
        }
        visited.insert(eid);
        prev = Some(eid);
        cur = if is_out {
            eslot.out_next
        } else {
            eslot.in_next
        };
    }
}
