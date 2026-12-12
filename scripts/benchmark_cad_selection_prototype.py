"""Synthetic ordered ID selection prototype; NOT a NODES product benchmark."""
import random
import statistics
import time


def reference_add(selected, candidates):
    result = list(selected)
    for item in candidates:
        if item not in result:
            result.append(item)
    return result


def reference_remove(selected, candidates):
    return [item for item in selected if item not in candidates]


def reference_invert(selected, eligible):
    result = []
    for item in eligible:
        if item not in selected and item not in result:
            result.append(item)
    return result


def indexed_add(selected, candidates):
    # The caller supplies unique selected IDs, in their existing order.
    result = list(selected)
    seen = set(selected)
    for item in candidates:
        if item not in seen:
            seen.add(item)
            result.append(item)
    return result


def indexed_remove(selected, candidates):
    removed = set(candidates)
    return [item for item in selected if item not in removed]


def indexed_invert(selected, eligible):
    seen = set(selected)
    result = []
    for item in eligible:
        if item not in seen:
            seen.add(item)
            result.append(item)
    return result


OPERATIONS = (
    ("add", reference_add, indexed_add),
    ("remove", reference_remove, indexed_remove),
    ("invert", reference_invert, indexed_invert),
)


def verify():
    assert indexed_add([8, 3], [3, 2, 2, 1]) == [8, 3, 2, 1]
    assert indexed_remove([8, 3, 2, 1], [2, 2, 99]) == [8, 3, 1]
    assert indexed_invert([8, 99], [3, 8, 3, 1]) == [3, 1]
    # Stale and ineligible IDs are not implicitly admitted by inversion.
    assert indexed_invert([99], []) == []
    rng = random.Random(20261208)
    checks = 0
    for selected, candidates in [([], []), ([], [3, 3]), ([3], []), ([3], [3])]:
        for _, baseline, candidate in OPERATIONS:
            assert baseline(selected, candidates) == candidate(selected, candidates)
            checks += 1
    for _ in range(1000):
        selected = rng.sample(range(100), rng.randrange(101))
        candidates = [rng.randrange(120) for _ in range(rng.randrange(200))]
        for _, baseline, candidate in OPERATIONS:
            expected = baseline(selected, candidates)
            actual = candidate(selected, candidates)
            assert actual == expected
            assert len(actual) == len(set(actual))
            checks += 1
    return checks + 4


def benchmark(size=10_000, repeats=5):
    rng = random.Random(20261208)
    eligible = list(range(size))
    rng.shuffle(eligible)
    selected = eligible[::2]
    for name, baseline, candidate in OPERATIONS:
        candidates = eligible if name == "invert" else eligible + eligible[::5]
        expected = baseline(selected, candidates)
        assert candidate(selected, candidates) == expected
        samples = [[], []]
        methods = (baseline, candidate)
        for rep in range(repeats):
            for index in (range(2) if rep % 2 == 0 else (1, 0)):
                start = time.perf_counter_ns()
                actual = methods[index](selected, candidates)
                elapsed = time.perf_counter_ns() - start
                assert actual == expected
                samples[index].append(elapsed / 1_000_000)
        old, new = map(statistics.median, samples)
        print(f"{name}: {size} IDs; median {old:.3f} -> {new:.3f} ms ({old / new:.1f}x); output={len(expected)}")


if __name__ == "__main__":
    print(f"Exact sequence checks passed: {verify()}")
    benchmark()
