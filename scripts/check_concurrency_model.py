#!/usr/bin/env python3
"""Bounded, dependency-free SC interleaving oracle for NODES issue #1390."""
from collections import deque
from typing import NamedTuple


class Violation(Exception):
    pass


def require(condition, message):
    if not condition:
        raise Violation(message)


def explore(initial, transitions, check, terminal):
    """BFS over complete states; predecessor traces give shortest witnesses."""
    parents = {initial: None}
    queue = deque([initial])
    edges = leaves = 0
    while queue:
        state = queue.popleft()
        try:
            check(state)
            successors = list(transitions(state))
            if not successors:
                terminal(state)
                leaves += 1
        except Violation as error:
            trace = []
            while parents[state] is not None:
                state, action = parents[state]
                trace.append(action)
            raise Violation(f"{error}; trace: {' -> '.join(reversed(trace))}") from None
        for action, nxt in successors:
            edges += 1
            if nxt not in parents:
                if len(parents) >= 100_000:
                    raise RuntimeError("state bound exceeded (not a pass)")
                parents[nxt] = (state, action)
                queue.append(nxt)
    require(leaves > 0, "no terminal state")
    return len(parents), edges, leaves


class Mail(NamedTuple):
    sent: int = 0
    pending: int = 0
    wake: bool = False
    taking: bool = False
    sender_open: bool = True
    receiver_open: bool = True
    delivered: tuple = ()
    released: tuple = ()
    staged: int = 0


def mailbox(mutant=None, early_close=False):
    def steps(s):
        if s.sender_open and s.sent < 2 and not s.staged:
            n = s.sent + 1
            if not s.receiver_open:
                yield "send rejected", s._replace(sent=n, released=s.released + (n,))
            elif mutant == "unlocked_signal":
                yield "signal before unlocked publish", s._replace(wake=True, staged=n)
            else:
                old = (s.pending,) if s.pending else ()
                yield f"send {n}", s._replace(sent=n, pending=n, wake=True,
                                               released=s.released + old)
        if s.staged:
            old = (s.pending,) if s.pending else ()
            yield "publish without wake", s._replace(sent=s.staged, pending=s.staged,
                                                      staged=0, released=s.released + old)
        if s.sender_open and s.sent == 2 and not s.staged:
            yield "sender closes", s._replace(sender_open=False)
        if s.receiver_open and s.wake and not s.taking:
            yield "consume wake", s._replace(wake=False, taking=True)
        if s.receiver_open and s.taking:
            got = (s.pending,) if s.pending else ()
            yield "take snapshot", s._replace(taking=False, pending=0,
                                               delivered=s.delivered + got)
        if s.receiver_open and (early_close or
                                (not s.sender_open and not s.wake and not s.taking)):
            old = (s.pending,) if s.pending else ()
            released = s.released if mutant == "leak" else s.released + old
            yield "receiver closes", s._replace(receiver_open=False, pending=0,
                                                 taking=False, wake=False, released=released)

    def check(s):
        live = (s.pending,) if s.pending else ()
        require(sorted(s.delivered + s.released + live) == list(range(1, s.sent + 1)),
                "snapshot lost, leaked or duplicated")
        require(tuple(sorted(set(s.delivered))) == s.delivered, "out-of-order delivery")
        if not early_close and not s.receiver_open:
            require(s.delivered and s.delivered[-1] == 2, "final snapshot/notification lost")

    def terminal(s):
        require(not s.sender_open and not s.receiver_open and not s.pending,
                "mailbox deadlock or retained snapshot")

    return explore(Mail(), steps, check, terminal)


# Request/result identities are (document, revision); 0 means no request.
# Revisions 1 and 2 belong to document A, 3 to document B. The document tag is
# an independent oracle, not an extra production field. UI edits coalesce.
class Ui(NamedTuple):
    revision: int = 1
    latest: int = 1
    flight: int = 1
    queued: int = 1
    running: int = 0
    checked: bool = False
    result: int = 0
    adopted: int = 0
    accepted: tuple = ()
    published: tuple = ()


def admission(mutant=None):
    def steps(s):
        if s.revision == 1:
            yield "edit A", s._replace(revision=2)
        if s.revision == 2:
            yield "replace with B", s._replace(revision=3, latest=3, flight=0, adopted=0)
        if not s.flight and s.adopted != s.revision:
            yield "submit latest", s._replace(flight=s.revision, latest=s.revision,
                                               queued=s.revision)
        if not s.running and s.queued:
            yield "worker takes request", s._replace(running=s.queued, queued=0)
        if s.running and not s.checked:
            if s.running == s.latest:
                yield "worker checks revision", s._replace(checked=True)
            else:
                yield "worker cancels obsolete request", s._replace(running=0)
        if s.running and s.checked:
            # Revision may change after final check but before mailbox send.
            yield "publish candidate", s._replace(result=s.running, running=0, checked=False,
                                                   published=s.published + (s.running,))
        if mutant == "duplicate" and s.published and not s.result:
            yield "duplicate worker publication", s._replace(result=s.published[-1],
                                                               published=s.published + (s.published[-1],))
        if s.result:
            r = s.result
            flight = 0 if s.flight == r else s.flight
            accept = (r == s.revision or (r < s.revision and
                      (r > s.adopted if s.adopted else s.flight == r)))
            if mutant == "stale_admission":
                accept = r <= s.revision
            yield f"UI receives {r}", s._replace(result=0, flight=flight,
                adopted=r if accept else s.adopted,
                accepted=s.accepted + (r,) if accept else s.accepted)

    def check(s):
        require(len(set(s.published)) == len(s.published), "double publication")
        require(tuple(sorted(set(s.accepted))) == s.accepted, "duplicate/nonmonotonic adoption")
        require(not (s.revision == 3 and s.adopted in (1, 2)), "cross-document stale result")
        require(s.adopted <= s.revision, "future result")

    def terminal(s):
        require(s.revision == s.adopted == 3 and not (s.flight or s.queued or s.running or s.result),
                "latest evaluation never adopted")

    return explore(Ui(), steps, check, terminal)


# Two lanes claim distinct endpoint jobs; a repeated consumer demand is already
# deduplicated by endpoint. A successful old key may survive cancellation but
# is invalid for a changed key. -1 is cancellation, not a semantic error.
class Cache(NamedTuple):
    next_job: int = 0
    lanes: tuple = (0, 0)  # 0 idle, 1/2 claimed, 3 exited
    slots: tuple = (0, 0)  # 0 missing, -1 stopped, 11/12 successful
    claims: tuple = ()
    cancelled: bool = False
    stored: tuple = (0, 0)
    committed: bool = False
    resumed: tuple = ()


def cache(mutant=None):
    def put(items, index, value):
        return items[:index] + (value,) + items[index + 1:]

    def steps(s):
        if not s.cancelled and not s.committed:
            yield "cancel", s._replace(cancelled=True)
        for i, lane in enumerate(s.lanes):
            if lane == 0:
                if s.next_job < 2 and not s.cancelled:
                    job = s.next_job + 1
                    advance = s.next_job if mutant == "duplicate_claim" and i == 0 else job
                    yield f"lane {i} claims {job}", s._replace(next_job=advance,
                        lanes=put(s.lanes, i, job), claims=s.claims + (job,))
                else:
                    yield f"lane {i} exits", s._replace(lanes=put(s.lanes, i, 3))
            elif lane != 3 and mutant != "deadlock":
                value = -1 if s.cancelled else 10 + lane
                yield f"lane {i} finishes {lane}", s._replace(lanes=put(s.lanes, i, 0),
                    slots=put(s.slots, lane - 1, value))
        if s.lanes == (3, 3) and not s.committed:
            stored = tuple(v if v > 0 or mutant == "cache_cancelled" else 0 for v in s.slots)
            yield "owner joins and commits", s._replace(stored=stored, committed=True)
        if s.committed and not s.resumed:
            # Revision 2 has a different semantic input; both ports change.
            fresh = tuple(v or 21 + i for i, v in enumerate(s.stored)) if mutant == "stale_key" else (21, 22)
            if mutant == "port_alias":
                fresh = (fresh[0], fresh[0])
            yield "resume with changed key", s._replace(resumed=fresh)

    def check(s):
        require(len(set(s.claims)) == len(s.claims), "double computation/claim")
        require(all(v >= 0 for v in s.stored), "cancellation cached as semantic result")
        if s.committed and not s.cancelled:
            require(s.stored == (11, 12), "missing or misordered port results")
        if s.resumed:
            require(s.resumed == (21, 22), "stale cache or aliased output")

    def terminal(s):
        require(s.lanes == (3, 3) and s.committed and bool(s.resumed), "worker deadlock")

    return explore(Cache(), steps, check, terminal)


def main():
    cases = [("mailbox/drain", lambda: mailbox()),
             ("mailbox/close", lambda: mailbox(early_close=True)),
             ("revision/admission", admission), ("cache/lanes", cache)]
    for name, run in cases:
        states, edges, leaves = run()
        print(f"PASS {name}: states={states} edges={edges} terminal={leaves}")
    mutants = [("unlocked_signal", lambda: mailbox("unlocked_signal"), "notification lost"),
               ("leak", lambda: mailbox("leak", True), "leaked"),
               ("stale_admission", lambda: admission("stale_admission"), "cross-document"),
               ("duplicate", lambda: admission("duplicate"), "double publication"),
               ("duplicate_claim", lambda: cache("duplicate_claim"), "double computation"),
               ("deadlock", lambda: cache("deadlock"), "worker deadlock"),
               ("cache_cancelled", lambda: cache("cache_cancelled"), "cancellation cached"),
               ("stale_key", lambda: cache("stale_key"), "stale cache"),
               ("port_alias", lambda: cache("port_alias"), "aliased output")]
    for name, run, expected in mutants:
        try:
            run()
        except Violation as error:
            if expected not in str(error):
                raise AssertionError(f"wrong witness for {name}: {error}") from error
            print(f"KILLED {name}: {error}")
        else:
            raise AssertionError(f"surviving mutant: {name}")


if __name__ == "__main__":
    main()
