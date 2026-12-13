//! Bounded reuse of compiled Expression node programs across graph evaluations.
//! Only syntax/compilation results are shared; every invocation evaluates fresh variables.
use crate::expr::{CompiledExpr, MAX_EXPR_LEN};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

// Graph workers may be recreated on every evaluation, so a thread-local cache
// would miss on those workers. A small process-local LRU shares immutable programs
// across workers without changing the evaluator, cluster or persisted node state.
const CAPACITY: usize = 64;
const MAX_SOURCE_BYTES: usize = MAX_EXPR_LEN * 4;
type Compilation = Result<Arc<CompiledExpr>, String>;

struct Entry {
    source: String,
    compilation: Compilation,
}

struct ExpressionCache {
    entries: VecDeque<Entry>,
}

impl ExpressionCache {
    const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    fn get(&mut self, source: &str) -> Compilation {
        // Never copy an arbitrarily long script into the cache. The parser still
        // supplies the original diagnostic, including its character-based limit.
        if source.len() > MAX_SOURCE_BYTES {
            return CompiledExpr::compile(source).map(Arc::new);
        }

        if let Some(index) = self.entries.iter().position(|entry| entry.source == source)
            && let Some(entry) = self.entries.remove(index)
        {
            let compilation = entry.compilation.clone();
            self.entries.push_front(entry);
            return compilation;
        }

        // Compilation is strictly bounded by the existing parser limits. Keep
        // it inside the lock to avoid compiling the same cold key concurrently.
        // Parse errors are deterministic and bounded too; evaluation errors are
        // never cached here.
        let compilation = CompiledExpr::compile(source).map(Arc::new);
        if self.entries.len() == CAPACITY {
            self.entries.pop_back();
        }
        self.entries.push_front(Entry {
            source: source.to_owned(),
            compilation: compilation.clone(),
        });
        compilation
    }
}

static CACHE: Mutex<ExpressionCache> = Mutex::new(ExpressionCache::new());

pub(super) fn compile_cached(source: &str) -> Compilation {
    // Return an Arc, so the lock is never held during scalar/tree evaluation.
    // If another thread poisoned the cache, preserve the uncached behavior.
    match CACHE.lock() {
        Ok(mut cache) => cache.get(source),
        Err(_) => CompiledExpr::compile(source).map(Arc::new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::{MAX_EXPR_DEPTH, parse};

    #[test]
    fn exact_source_reuses_program_but_variables_and_edits_are_fresh() {
        let mut cache = ExpressionCache::new();
        let first = cache.get("x/y").unwrap();
        let again = cache.get("x/y").unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(first.eval([6., 2., 0., 0.]).unwrap(), 3.);
        assert!(again.eval([6., 0., 0., 0.]).is_err());
        assert_eq!(again.eval([6., 3., 0., 0.]).unwrap(), 2.);

        let edited = cache.get("x*y").unwrap();
        assert!(!Arc::ptr_eq(&first, &edited));
        assert_eq!(edited.eval([6., 3., 0., 0.]).unwrap(), 18.);
        let full_width = cache.get("ｘ／ｙ").unwrap();
        assert!(!Arc::ptr_eq(&first, &full_width));
        assert_eq!(full_width.eval([6., 3., 0., 0.]).unwrap(), 2.);
        assert!(Arc::ptr_eq(&first, &cache.get("x/y").unwrap()));
    }

    #[test]
    fn invalid_sources_preserve_diagnostics_and_oversize_is_not_retained() {
        let mut cache = ExpressionCache::new();
        let deep = format!(
            "{}x{}",
            "(".repeat(MAX_EXPR_DEPTH + 1),
            ")".repeat(MAX_EXPR_DEPTH + 1)
        );
        for source in ["", "x+", "sqrt(1,2)", deep.as_str()] {
            let expected = parse(source).unwrap_err();
            assert_eq!(cache.get(source).unwrap_err(), expected);
            let count = cache.entries.len();
            assert_eq!(cache.get(source).unwrap_err(), expected);
            assert_eq!(cache.entries.len(), count);
            assert_eq!(cache.entries.front().unwrap().source, source);
        }
        let overlong = "x".repeat(MAX_SOURCE_BYTES + 1);
        let count = cache.entries.len();
        assert_eq!(
            cache.get(&overlong).unwrap_err(),
            parse(&overlong).unwrap_err()
        );
        assert_eq!(cache.entries.len(), count);
        assert_eq!(cache.get("x+1").unwrap().eval([2., 0., 0., 0.]), Ok(3.));
    }

    #[test]
    fn bounded_lru_keeps_recent_programs_and_eviction_is_safe() {
        let mut cache = ExpressionCache::new();
        let first = cache.get("x+0").unwrap();
        let second = cache.get("x+1").unwrap();
        for i in 2..CAPACITY {
            cache.get(&format!("x+{i}")).unwrap();
        }
        assert_eq!(cache.entries.len(), CAPACITY);
        assert!(Arc::ptr_eq(&first, &cache.get("x+0").unwrap()));
        cache.get("x+10000").unwrap();
        assert_eq!(cache.entries.len(), CAPACITY);
        assert!(Arc::ptr_eq(&first, &cache.get("x+0").unwrap()));
        let recompiled = cache.get("x+1").unwrap();
        assert!(!Arc::ptr_eq(&second, &recompiled));
        assert_eq!(second.eval([3., 0., 0., 0.]), Ok(4.));
        assert_eq!(recompiled.eval([3., 0., 0., 0.]), Ok(4.));
    }

    #[test]
    fn shared_cache_is_safe_across_concurrent_workers() {
        let cache = Mutex::new(ExpressionCache::new());
        std::thread::scope(|scope| {
            let cache = &cache;
            let workers: Vec<_> = (0..8)
                .map(|i| {
                    scope.spawn(move || {
                        let program = cache.lock().unwrap().get("x*x+1").unwrap();
                        assert_eq!(
                            program.eval([f64::from(i), 0., 0., 0.]),
                            Ok(f64::from(i * i + 1))
                        );
                        program
                    })
                })
                .collect();
            let programs: Vec<_> = workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .collect();
            assert!(
                programs
                    .iter()
                    .all(|program| Arc::ptr_eq(&programs[0], program))
            );
        });
        assert_eq!(cache.lock().unwrap().entries.len(), 1);
    }

    /// Informational paired microbenchmark: no unstable wall-clock assertion in CI.
    #[test]
    #[ignore = "manual paired benchmark"]
    fn bench_expression_cache_against_recompile() {
        use std::hint::black_box;
        use std::time::Instant;

        let source = "sin(x*2)+sin(x*2)+sqrt(25)+3*4+y";
        compile_cached(source).unwrap();
        for round in 0..5 {
            let start = Instant::now();
            for i in 0..100_000 {
                let vars = black_box([f64::from(i) / 100_000., 1., 0., 0.]);
                let program = CompiledExpr::compile(black_box(source)).unwrap();
                black_box(program.eval(vars).unwrap());
            }
            let uncached = start.elapsed();
            let start = Instant::now();
            for i in 0..100_000 {
                let vars = black_box([f64::from(i) / 100_000., 1., 0., 0.]);
                let program = compile_cached(black_box(source)).unwrap();
                black_box(program.eval(vars).unwrap());
            }
            eprintln!(
                "round {round}: recompile={uncached:?} cached={:?}",
                start.elapsed()
            );
        }
    }
}
