# Windows process-memory limit audit

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

Independent Windows Job Object commit-limit fixture: existing oversized project open and mesh import rejection, Japanese UI error, and current unsaved document preservation. No allocator, evaluator cache, recovery, or format implementation changes. Distinct from #1561 (bounded fault injection/soak), #1529 (scratch/caches), #1209 (native decoder), #1674 (UI resource counters).

A process commit limit is not a 16 GiB machine, and a guarded oversized input is not an allocation failure. Real physical laptop pressure and unhandled allocation failures remain separate evidence. Draft only; do not merge.
