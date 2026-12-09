//! A single background scene builder with latest-only request/result mailboxes.
//! Keep canonical geometry, meshing policy and manufacturing diagnostics unchanged.
use super::{PreviewItem, Scene, Viewport};
use eframe::egui;
use nodes::latest_channel::{self, LatestReceiver, LatestSender};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

struct Request {
    ticket: u64,
    items: Arc<Vec<PreviewItem>>,
    hash: u64,
    selection_hash: u64,
}

pub(super) struct ResultScene {
    pub ticket: u64,
    pub scene: Scene,
    pub hash: u64,
    pub selection_hash: u64,
}

pub(super) struct SceneWorker {
    requests: LatestSender<Request>,
    pub results: LatestReceiver<ResultScene>,
    latest: Arc<AtomicU64>,
}

impl SceneWorker {
    pub(super) fn new(ctx: egui::Context) -> Option<Self> {
        let (requests, incoming) = latest_channel::channel::<Request>();
        let (outgoing, results) = latest_channel::channel::<ResultScene>();
        let latest = Arc::new(AtomicU64::new(0));
        let revision = Arc::clone(&latest);
        let _ = std::thread::Builder::new()
            .name("nodes-preview-scene".into())
            .spawn(move || {
                while let Ok(request) = incoming.recv() {
                    let cancelled = || revision.load(Ordering::Relaxed) != request.ticket;
                    let Some(scene) = Viewport::build_scene(&request.items, &cancelled) else {
                        continue;
                    };
                    if cancelled() {
                        continue;
                    }
                    // A cancellation racing this send is checked again by the UI
                    // against its pending ticket before any scene is installed.
                    if outgoing
                        .send(ResultScene {
                            ticket: request.ticket,
                            scene,
                            hash: request.hash,
                            selection_hash: request.selection_hash,
                        })
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self {
            requests,
            results,
            latest,
        })
    }

    pub(super) fn submit(
        &self,
        items: Arc<Vec<PreviewItem>>,
        hash: u64,
        selection_hash: u64,
    ) -> Option<u64> {
        let ticket = self.latest.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        self.requests
            .send(Request {
                ticket,
                items,
                hash,
                selection_hash,
            })
            .ok()?;
        Some(ticket)
    }

    pub(super) fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for SceneWorker {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::{Mesh, Tree, Value};
    use std::time::{Duration, Instant};

    fn point(id: u64) -> Arc<Vec<PreviewItem>> {
        Arc::new(vec![PreviewItem {
            node_id: id,
            tree: Tree::single(Value::Point([id as f64, 0.0, 0.0])),
            selected: true,
        }])
    }

    #[test]
    fn latest_scene_ticket_wins_even_if_old_result_was_already_sent() {
        // Manually controlled mailboxes exercise the same production submission
        // and result-adoption path without relying on worker timing.
        let (requests, incoming) = latest_channel::channel();
        let (outgoing, results) = latest_channel::channel();
        let mut view = Viewport::new_async(egui::Context::default());
        view.scene_worker = Some(SceneWorker {
            requests,
            results,
            latest: Arc::new(AtomicU64::new(0)),
        });
        let first = point(1);
        assert!(!view.prepare_shared(&first));
        let first_request = incoming.try_recv().unwrap();
        let first_scene = Viewport::build_scene(&first_request.items, &|| false).unwrap();
        assert!(
            outgoing
                .send(ResultScene {
                    ticket: first_request.ticket,
                    scene: first_scene,
                    hash: first_request.hash,
                    selection_hash: first_request.selection_hash,
                })
                .is_ok()
        );

        // The old result remains queued even after 1000 further submissions.
        for id in 2..1002 {
            assert!(!view.prepare_shared(&point(id)));
        }
        let final_items = point(1002);
        assert!(!view.prepare_shared(&final_items));
        let final_request = incoming.try_recv().unwrap();
        assert_eq!(final_request.items[0].node_id, 1002);
        assert!(incoming.try_recv().is_err());
        assert!(!view.prepare_shared(&final_items));
        assert!(
            view.scene.points.is_empty(),
            "stale completion was installed"
        );

        let final_scene = Viewport::build_scene(&final_request.items, &|| false).unwrap();
        assert!(
            outgoing
                .send(ResultScene {
                    ticket: final_request.ticket,
                    scene: final_scene,
                    hash: final_request.hash,
                    selection_hash: final_request.selection_hash,
                })
                .is_ok()
        );
        assert!(view.prepare_shared(&final_items));
        assert_eq!(view.scene.points[0].node_id, 1002);
        assert!(!view.scene_pending());

        let old_document = point(2000);
        assert!(!view.prepare_shared(&old_document));
        let old_request = incoming.try_recv().unwrap();
        view.reset();
        assert!(
            outgoing
                .send(ResultScene {
                    ticket: old_request.ticket,
                    scene: Viewport::build_scene(&old_request.items, &|| false).unwrap(),
                    hash: old_request.hash,
                    selection_hash: old_request.selection_hash,
                })
                .is_ok()
        );
        let new_document = point(3000);
        assert!(!view.prepare_shared(&new_document));
        assert!(!view.prepare_shared(&new_document));
        assert!(view.scene.points.is_empty());
        assert_eq!(incoming.try_recv().unwrap().items[0].node_id, 3000);
    }

    #[test]
    fn scene_build_cooperatively_stops_between_values() {
        use std::cell::Cell;
        let items = vec![PreviewItem {
            node_id: 1,
            tree: Tree::single(Value::Point([0.0; 3])),
            selected: false,
        }];
        let calls = Cell::new(0);
        assert!(
            Viewport::build_scene(&items, &|| {
                calls.set(calls.get() + 1);
                calls.get() >= 2
            })
            .is_none()
        );
    }

    fn grid(n: u32) -> Arc<Vec<PreviewItem>> {
        let mut mesh = Mesh::default();
        for y in 0..=n {
            for x in 0..=n {
                mesh.vertices.push([f64::from(x), f64::from(y), 0.0]);
            }
        }
        for y in 0..n {
            for x in 0..n {
                let a = y * (n + 1) + x;
                let b = a + n + 1;
                mesh.triangles.extend([[a, a + 1, b], [a + 1, b + 1, b]]);
            }
        }
        Arc::new(vec![PreviewItem {
            node_id: 1,
            tree: Tree::single(Value::Mesh(Arc::new(mesh))),
            selected: true,
        }])
    }

    #[test]
    fn single_large_mesh_checks_cancellation_during_expansion() {
        use std::cell::Cell;
        let items = grid(64);
        let calls = Cell::new(0);
        assert!(
            Viewport::build_scene(&items, &|| {
                calls.set(calls.get() + 1);
                calls.get() >= 8
            })
            .is_none()
        );
        assert_eq!(calls.get(), 8);
    }

    #[test]
    fn async_scene_matches_synchronous_scene() {
        let items = grid(16);
        let reference = Viewport::build_scene(&items, &|| false).unwrap();
        let mut view = Viewport::new_async(egui::Context::default());
        assert!(!view.prepare_shared(&items));
        let deadline = Instant::now() + Duration::from_secs(30);
        while !view.prepare_shared(&items) {
            assert!(!view.scene_failed());
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(view.scene.triangles.len(), reference.triangles.len());
        assert_eq!(view.scene.total_triangles, reference.total_triangles);
        assert_eq!(view.scene.invalid, reference.invalid);
        assert_eq!(view.scene.reduced, reference.reduced);
        for (actual, expected) in view.scene.triangles.iter().zip(&reference.triangles) {
            assert_eq!(actual.p, expected.p);
            assert_eq!(actual.normals, expected.normals);
            assert_eq!(actual.face, expected.face);
            assert_eq!(actual.plate, expected.plate);
            assert_eq!(actual.node_id, expected.node_id);
            assert_eq!(actual.selected, expected.selected);
        }
        assert_eq!(view.scene.report.is_some(), reference.report.is_some());
    }

    /// Separates UI dispatch/poll latency from completed scene latency.
    /// This is a CPU scene preparation benchmark, not a native GUI frame test.
    #[test]
    #[ignore = "manual release latency benchmark"]
    fn benchmark_async_scene_latency() {
        for n in [32, 224, 400] {
            let items = grid(n);
            let mut synchronous = Viewport::default();
            let start = Instant::now();
            assert!(synchronous.prepare_shared(&items));
            let sync_ms = start.elapsed().as_secs_f64() * 1000.0;
            let mut asynchronous = Viewport::new_async(egui::Context::default());
            let start = Instant::now();
            assert!(!asynchronous.prepare_shared(&items));
            let dispatch_ms = start.elapsed().as_secs_f64() * 1000.0;
            let mut max_poll = 0.0_f64;
            let deadline = start + Duration::from_secs(60);
            loop {
                let poll = Instant::now();
                let ready = asynchronous.prepare_shared(&items);
                max_poll = max_poll.max(poll.elapsed().as_secs_f64() * 1000.0);
                if ready {
                    break;
                }
                assert!(!asynchronous.scene_failed());
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(
                synchronous.scene.triangles.len(),
                asynchronous.scene.triangles.len()
            );
            println!(
                "source_faces={} sync_ms={sync_ms:.3} dispatch_ms={dispatch_ms:.3} max_poll_ms={max_poll:.3} completed_ms={:.3}",
                2 * n * n,
                start.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
}
