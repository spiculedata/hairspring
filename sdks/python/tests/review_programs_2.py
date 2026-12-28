# ruff: noqa
"""Twenty-eight programs written separately from the explorer: all correct except `stream_early_exit` (see
test_explore_review2). `P` maps a name to the scenario and the names of the tasks to cancel."""

import asyncio, contextlib, heapq, collections, weakref, time, random, logging, functools, itertools
import hairspring as hs
from hairspring.explore import external

ct = asyncio.create_task


def G(*a):
    return asyncio.gather(*a, return_exceptions=True)


P = {}


def prog(*targets):
    def d(f):
        P[f.__name__] = (f, targets)
        return f

    return d


CE = asyncio.CancelledError


class Pool:
    def __init__(s, n):
        s.free = collections.deque(range(n))
        s.n = n
        s.w = collections.deque()
        s.out = set()

    def _put(s, c):
        while s.w:
            f = s.w.popleft()
            if not f.done():
                f.set_result(c)
                return
        s.free.append(c)

    @contextlib.asynccontextmanager
    async def get(s, t):
        if s.free:
            c = s.free.popleft()
        else:
            f = asyncio.get_running_loop().create_future()
            s.w.append(f)
            try:
                async with asyncio.timeout(t):
                    c = await f
            except BaseException:
                if f.done() and not f.cancelled():
                    s._put(f.result())
                else:
                    with contextlib.suppress(ValueError):
                        s.w.remove(f)
                raise
        hs.always(c not in s.out, "pool.excl", "m")
        s.out.add(c)
        try:
            yield c
        finally:
            s.out.discard(c)
            s._put(c)


@prog("u0", "u2")
async def conn_pool():
    p = Pool(2)
    ok = []

    async def user(i):
        try:
            async with p.get(1.5) as c:
                await external("q")
                ok.append(i)
        except TimeoutError:
            ok.append(-i)

    await G(*[ct(user(i), name=f"u{i}") for i in range(5)])
    hs.always(sorted(p.free) == [0, 1] and not p.w, "pool.full", "all back", len(p.free))


@prog("c")
async def retry_backoff():
    n = 0
    res = []

    async def call():
        nonlocal n
        n += 1
        k = n
        await external("rpc")
        if k < 4:
            raise ConnectionError(k)
        return k

    async def c():
        r = random.Random()
        for a in range(6):
            try:
                res.append(await asyncio.wait_for(call(), 30))
                return
            except ConnectionError:
                await asyncio.sleep(0.1 * 2**a * (1 + r.random()))
        raise AssertionError("exhausted")

    t = ct(c(), name="c")
    await G(t)
    if not t.cancelled():
        t.result()
        hs.always(res == [4], "retry", "m")


@prog("r1", "r3")
async def rate_limiter():
    loop = asyncio.get_running_loop()
    lock = asyncio.Lock()
    stamps = []
    next_ = 0.0
    RATE = 0.25

    async def acquire():
        nonlocal next_
        async with lock:
            d = next_ - loop.time()
            if d > 0:
                await asyncio.sleep(d)
            now = loop.time()
            stamps.append(now)
            next_ = now + RATE

    async def r(i):
        await acquire()
        await external("send")

    await G(*[ct(r(i), name=f"r{i}") for i in range(5)])
    hs.always(all(b - a >= RATE - 1e-6 for a, b in zip(stamps, stamps[1:])), "rate", "m")


class Flight:
    def __init__(s, f):
        s.f = f
        s.t = {}

    async def get(s, k):
        t = s.t.get(k)
        if t is None:
            t = s.t[k] = ct(s.f(k))
            t.add_done_callback(lambda _: s.t.pop(k, None))
        return await asyncio.shield(t)


@prog("a", "b")
async def single_flight_ok():
    n = 0

    async def load(k):
        nonlocal n
        n += 1
        await external("db")
        return k * 2

    fl = Flight(load)
    got = []

    async def w():
        got.append(await fl.get(3))

    await G(*[ct(w(), name=x) for x in "abc"])
    hs.always(n == 1 and set(got) == {6} and len(got) >= 2, "flight", "m", n, len(got))


@prog("a", "b")
async def single_flight_error():
    async def load(k):
        await external("db")
        raise KeyError(k)

    fl = Flight(load)
    got = []

    async def w():
        try:
            await fl.get(3)
        except KeyError:
            got.append(1)

    await G(*[ct(w(), name=x) for x in "abc"])
    hs.always(len(got) >= 2, "flighterr", "m", len(got))


@prog("stopper", "w0")
async def worker_pool():
    q = asyncio.Queue(3)
    done = []

    async def w(i):
        while (x := await q.get()) is not None:
            await external("job")
            done.append(x)

    ws = [ct(w(i), name=f"w{i}") for i in range(3)]

    async def stop():
        for i in range(6):
            await q.put(i)
        for _ in ws:
            await q.put(None)

    s = ct(stop(), name="stopper")
    await asyncio.wait([s, *ws], return_when=asyncio.ALL_COMPLETED, timeout=60)
    for t in (s, *ws):
        t.cancel()
    await G(s, *ws)
    hs.always(len(set(done)) == len(done), "wp.once", "m")
    if not s.cancelled() and not ws[0].cancelled():
        hs.always(sorted(done) == list(range(6)), "wp.all", "m", len(done))


class Broker:
    def __init__(s):
        s.subs = {}

    @contextlib.asynccontextmanager
    async def sub(s, topic):
        q = asyncio.Queue()
        s.subs.setdefault(topic, []).append(q)
        try:
            yield q
        finally:
            s.subs[topic].remove(q)
            if not s.subs[topic]:
                del s.subs[topic]

    def pub(s, topic, m):
        for q in s.subs.get(topic, ()):
            q.put_nowait(m)


@prog("s0", "pub")
async def pubsub():
    b = Broker()
    got = {0: [], 1: []}
    ready = asyncio.Barrier(3)

    async def sub(i):
        async with b.sub("t") as q:
            r.append(1)
            go.set()
            while (m := await q.get()) is not None:
                got[i].append(m)
                await external("handle")

    r = []
    go = asyncio.Event()

    async def pub():
        try:
            for i in range(4):
                await asyncio.sleep(0.1)
                b.pub("t", i)
        finally:
            b.pub("t", None)

    ss = [ct(sub(i), name=f"s{i}") for i in range(2)]
    await asyncio.sleep(0)
    p = ct(pub(), name="pub")
    await G(p, *ss)
    hs.always(b.subs == {}, "ps.unsub", "m")
    hs.always(got[1] == list(range(len(got[1]))), "ps.order", "m")
    if not p.cancelled():
        hs.always(got[1] == [0, 1, 2, 3], "ps.all", "m")


@prog("hb", "job")
async def heartbeat_watchdog():
    last = time.monotonic()
    fired = []
    stop = asyncio.Event()

    async def hb():
        nonlocal last
        while not stop.is_set():
            last = time.monotonic()
            with contextlib.suppress(TimeoutError):
                await asyncio.wait_for(stop.wait(), 1)

    async def dog():
        while not stop.is_set():
            if time.monotonic() - last > 60:
                fired.append(1)
            with contextlib.suppress(TimeoutError):
                await asyncio.wait_for(stop.wait(), 5)

    async def job():
        try:
            for _ in range(5):
                await external("w")
                await asyncio.sleep(2)
        finally:
            stop.set()

    await G(ct(hb(), name="hb"), ct(dog()), ct(job(), name="job"))
    hs.always(not fired, "dog", "m")


def alru(n):
    def deco(fn):
        c = collections.OrderedDict()

        async def w(k):
            if k in c:
                c.move_to_end(k)
                return c[k]
            v = await fn(k)
            c[k] = v
            c.move_to_end(k)
            while len(c) > n:
                c.popitem(last=False)
            hs.always(len(c) <= n, "lru.size", "m")
            return v

        w.c = c
        return w

    return deco


@prog("x1")
async def async_lru():
    @alru(3)
    async def f(k):
        await external("f")
        return k * k

    async def x(s):
        for i in range(6):
            k = (i * s) % 5
            hs.always(await f(k) == k * k, "lru.val", "m")

    await G(*[ct(x(i), name=f"x{i}") for i in range(1, 4)])
    hs.always(len(f.c) <= 3, "lru.end", "m")


@prog("writer", "p1")
async def batching_writer():
    q = asyncio.Queue()
    flushed = []

    async def flush(b):
        await external("disk")
        flushed.append(list(b))

    async def writer():
        closing = False
        while not closing:
            b = [await q.get()]
            try:
                async with asyncio.timeout(0.2):
                    while len(b) < 4 and b[-1] is not None:
                        b.append(await q.get())
            except TimeoutError:
                pass
            if b[-1] is None:
                b.pop()
                closing = True
            if b:
                await flush(b)

    async def prod(i):
        for j in range(4):
            q.put_nowait((i, j))
            await asyncio.sleep(0.07)

    w = ct(writer(), name="writer")
    await G(*[ct(prod(i), name=f"p{i}") for i in range(2)])
    q.put_nowait(None)
    await G(w)
    fl = [x for b in flushed for x in b]
    hs.always(all(1 <= len(b) <= 4 for b in flushed) and len(set(fl)) == len(fl), "bw.size", "m")
    if not w.cancelled():
        hs.always([x for x in fl if x[0] == 0] == [(0, j) for j in range(4)], "bw.all", "m", len(fl))


class Breaker:
    def __init__(s):
        s.fails = 0
        s.opened = None
        s.probing = False

    async def call(s, f):
        now = time.monotonic()
        if s.opened is not None:
            if now - s.opened < 1 or s.probing:
                raise RuntimeError("open")
            s.probing = True
        try:
            r = await f()
        except ConnectionError:
            s.fails += 1
            if s.fails >= 2:
                s.opened = time.monotonic()
            raise
        else:
            s.fails = 0
            s.opened = None
            return r
        finally:
            s.probing = False


@prog("c")
async def circuit_breaker():
    b = Breaker()
    up = False
    probes = 0
    mx = 0

    async def svc():
        nonlocal probes, mx
        probes += 1
        mx = max(mx, probes)
        try:
            await external("svc")
            if not up:
                raise ConnectionError
            return 1
        finally:
            probes -= 1

    for _ in range(2):
        with contextlib.suppress(ConnectionError):
            await b.call(svc)
    up = True
    await asyncio.sleep(1.5)
    mx = 0

    async def c():
        with contextlib.suppress(RuntimeError):
            return await b.call(svc)

    await G(ct(c(), name="c"), *[ct(c()) for _ in range(3)])
    hs.always(mx == 1, "cb.one", "m", mx)
    assert await b.call(svc) == 1


@prog("b0")
async def barrier_rounds():
    b = asyncio.Barrier(3)
    r = [0] * 3
    broken = []

    async def w(i):
        try:
            for _ in range(3):
                await external("phase")
                r[i] += 1
                await b.wait()
        except asyncio.BrokenBarrierError:
            broken.append(i)
        except CE:
            await b.abort()
            raise

    ts = [ct(w(i), name=f"b{i}") for i in range(3)]
    await G(*ts)
    hs.always(max(r) - min(r) <= 1, "bar", "m", *r)
    hs.always(ts[0].cancelled() or r == [3] * 3, "bar.all", "m")


@prog("cons", "prod")
async def priority_queue():
    q = asyncio.PriorityQueue()
    got = []

    async def prod():
        for p in (5, 1, 4, 2, 3):
            q.put_nowait((p, p))
        await external("late")
        q.put_nowait((0, 0))

    async def cons():
        while True:
            x = await q.get()
            try:
                got.append(x[0])
                await asyncio.sleep(0.001)
            finally:
                q.task_done()

    c = ct(cons(), name="cons")
    p = ct(prod(), name="prod")
    await G(p)
    if not c.cancelled():
        w = ct(q.join())
        await asyncio.wait([w, c], return_when=asyncio.FIRST_COMPLETED)
        w.cancel()
        await G(w)
    c.cancel()
    await G(c)
    s = [x for x in got if x]
    hs.always(s == sorted(s), "pq", "m", *got)


@prog("r")
async def stream_early_exit():
    opened = closed = 0

    async def rows():
        nonlocal opened, closed
        opened += 1
        try:
            for i in range(10):
                await external("row")
                yield i
        finally:
            await asyncio.sleep(0)
            closed += 1

    async def ev(src):
        async for x in src:
            if x % 2 == 0:
                yield x

    async def r():
        async with contextlib.aclosing(rows()) as a, contextlib.aclosing(ev(a)) as e:
            async for x in e:
                if x >= 4:
                    break
        return x

    t = ct(r(), name="r")
    await G(t)
    hs.always(opened == closed, "st", "m", opened, closed)
    hs.always(t.cancelled() or t.result() == 4, "st.v", "m")


@prog("svc")
async def structured_cancel():
    ev = []

    async def res(n):
        ev.append(("o", n))
        try:
            await asyncio.Event().wait()
        finally:
            await external("close")
            ev.append(("c", n))

    async def svc():
        async with asyncio.TaskGroup() as g:
            for i in range(3):
                g.create_task(res(i))
            await asyncio.sleep(0.5)
            raise ValueError("stop")

    t = ct(svc(), name="svc")
    await G(t)
    hs.always(sorted(n for k, n in ev if k == "o") == sorted(n for k, n in ev if k == "c"), "sc", "m", len(ev))


@prog("r0", "w0")
async def rw_lock():
    c = asyncio.Condition()
    rd = 0
    wr = False
    n = [0, 0]

    async def r():
        nonlocal rd
        async with c:
            await c.wait_for(lambda: not wr)
            rd += 1
        try:
            hs.always(not wr, "rw.r", "m")
            await external("r")
            n[0] += 1
        finally:
            rd -= 1
            k = ct(kick())
            ks.add(k)
            k.add_done_callback(ks.discard)

    async def kick():
        async with c:
            c.notify_all()

    ks = set()

    async def w():
        nonlocal wr
        async with c:
            await c.wait_for(lambda: not wr and rd == 0)
            wr = True
        try:
            hs.always(rd == 0, "rw.w", "m")
            await external("w")
            n[1] += 1
        finally:
            wr = False
            k = ct(kick())
            ks.add(k)
            k.add_done_callback(ks.discard)

    await G(*[ct(f(), name=f"{f.__name__}{i}") for i in range(3) for f in (r, w)])
    hs.always(sum(n) >= 5, "rw.n", "m", *n)


@prog("parent")
async def deadline_budget():
    loop = asyncio.get_running_loop()
    out = []

    async def step():
        await external("s")
        await asyncio.sleep(0.2)

    async def parent():
        try:
            async with asyncio.timeout(1.5) as tm:
                for i in range(5):
                    async with asyncio.timeout_at(tm.when()):
                        await step()
                    out.append(i)
        except TimeoutError:
            out.append("t")
        hs.always(asyncio.current_task().cancelling() == 0, "db", "m")

    t = ct(parent(), name="parent")
    await G(t)
    hs.always(t.cancelled() or out[-1] in (4, "t"), "db.o", "m")


@prog("h")
async def hedged_request():
    live = 0

    async def req(i):
        nonlocal live
        live += 1
        try:
            await external(f"r{i}")
            return i
        finally:
            live -= 1

    async def h():
        ts = [ct(req(0))]
        try:
            d, _ = await asyncio.wait(ts, timeout=0.05)
            if not d:
                ts.append(ct(req(1)))
                d, _ = await asyncio.wait(ts, return_when=asyncio.FIRST_COMPLETED)
            return next(iter(d)).result()
        finally:
            for t in ts:
                t.cancel()
            await G(*ts)

    t = ct(h(), name="h")
    await G(t)
    hs.always(live == 0, "hg", "m", live)
    hs.always(t.cancelled() or t.result() in (0, 1), "hg.r", "m")


@prog("d")
async def debounce():
    loop = asyncio.get_running_loop()
    fired = []
    h = None
    calls = []

    def trig(v):
        nonlocal h
        calls.append(v)
        if h:
            h.cancel()
        h = loop.call_later(0.5, fired.append, v)

    async def d():
        for i in range(4):
            trig(i)
            await external("key")

    await G(ct(d(), name="d"))
    await asyncio.sleep(2)
    hs.always(fired and fired[-1] == calls[-1] and fired == sorted(set(fired)), "deb", "m", *fired)


@prog("rd", "wr")
async def framed_stream():
    r = asyncio.StreamReader()
    got = []

    async def wr():
        try:
            for i in range(4):
                d = bytes([i]) * i
                f = len(d).to_bytes(2, "big") + d
                r.feed_data(f[:1])
                await external("net")
                r.feed_data(f[1:])
        finally:
            r.feed_eof()

    async def rd():
        while True:
            try:
                n = int.from_bytes(await r.readexactly(2), "big")
                got.append(await r.readexactly(n))
            except asyncio.IncompleteReadError:
                return

    await G(ct(wr(), name="wr"), ct(rd(), name="rd"))
    hs.always(got == [bytes([i]) * i for i in range(len(got))], "fr", "m", len(got))


@prog("req1")
async def rpc_mux():
    pend = {}
    wire = asyncio.Queue()
    ids = itertools.count()

    async def server():
        sub = set()

        async def one(m):
            await external("srv")
            f = pend.get(m[0])
            f and not f.done() and f.set_result(m[1] + 1)

        try:
            while True:
                t = ct(one(await wire.get()))
                sub.add(t)
                t.add_done_callback(sub.discard)
        finally:
            for t in list(sub):
                t.cancel()
            await G(*sub)

    async def call(x):
        i = next(ids)
        f = pend[i] = asyncio.get_running_loop().create_future()
        try:
            wire.put_nowait((i, x))
            return await asyncio.wait_for(f, 30)
        finally:
            del pend[i]

    s = ct(server())
    ts = [ct(call(i), name=f"req{i}") for i in range(4)]
    res = await G(*ts)
    s.cancel()
    await G(s)
    hs.always(not pend, "rpc.leak", "m")
    hs.always(all(r == i + 1 or isinstance(r, CE) and i == 1 for i, r in enumerate(res)), "rpc.v", "m")


@prog("l")
async def lazy_init_once():
    lock = asyncio.Lock()
    val = None
    n = 0

    async def get():
        nonlocal val, n
        if val is None:
            async with lock:
                if val is None:
                    v = await external("init", "V")
                    n += 1
                    val = v
        return val

    r = await G(*[ct(get(), name="l" if i == 0 else None) for i in range(4)])
    hs.always(n == 1 and r[1:] == ["V"] * 3, "li", "m", n)


@prog("sup")
async def supervisor_restart():
    starts = 0
    up = 0

    async def child():
        nonlocal starts, up
        starts += 1
        up += 1
        try:
            await external("run")
            if starts < 4:
                raise OSError("crash")
            await asyncio.Event().wait()
        finally:
            up -= 1

    async def sup():
        while True:
            t = ct(child())
            try:
                await t
            except OSError as e:
                logging.getLogger("x").debug("restart %s", e)
                await asyncio.sleep(0.1)
            finally:
                if not t.done():
                    t.cancel()
                    await G(t)

    s = ct(sup(), name="sup")
    await asyncio.sleep(20)
    s.cancel()
    await G(s)
    hs.always(up == 0 and starts <= 4, "sup", "m", starts, up)


@prog("m")
async def map_bounded():
    live = 0

    async def f(x):
        nonlocal live
        async with sem:
            live += 1
            hs.always(live <= 3, "mb", "m", live)
            try:
                await external("x")
                return -x
            finally:
                live -= 1

    sem = asyncio.BoundedSemaphore(3)

    async def m():
        async with asyncio.TaskGroup() as g:
            ts = [g.create_task(f(i)) for i in range(8)]
        return [t.result() for t in ts]

    t = ct(m(), name="m")
    await G(t)
    hs.always(live == 0 and not sem.locked(), "mb.end", "m")
    hs.always(t.cancelled() or t.result() == [-i for i in range(8)], "mb.v", "m")


@prog("prod", "sink")
async def pipeline():
    a = asyncio.Queue(1)
    b = asyncio.Queue(1)
    out = []

    async def prod():
        for i in range(5):
            await a.put(i)

    async def mid():
        while True:
            x = await a.get()
            await external("cpu")
            await b.put(x * x)

    async def sink():
        while len(out) < 5:
            out.append(await b.get())

    ts = [ct(prod(), name="prod"), ct(mid()), ct(sink(), name="sink")]
    await asyncio.wait(ts, return_when=asyncio.FIRST_COMPLETED)
    await asyncio.wait(ts[2:], timeout=60)
    for t in ts:
        t.cancel()
    await G(*ts)
    hs.always(out == [i * i for i in range(len(out))], "pl", "m", len(out))
    hs.always(ts[0].cancelled() or ts[2].cancelled() or len(out) == 5, "pl.all", "m", len(out))


@prog("tx1")
async def tx_rollback():
    db = {"a": 10, "b": 0}
    lock = asyncio.Lock()

    async def tx(n):
        async with lock:
            snap = dict(db)
            try:
                db["a"] -= n
                await external("log")
                db["b"] += n
                await asyncio.sleep(0)
            except BaseException:
                db.update(snap)
                raise

    await G(*[ct(tx(i), name=f"tx{i}") for i in range(1, 4)])
    hs.always(db["a"] + db["b"] == 10, "tx", "m", *db.values())


@prog("s")
async def session_ttl_weak():
    class S:
        pass

    live = weakref.WeakValueDictionary()
    exp = []

    async def s():
        o = S()
        live[1] = o
        weakref.finalize(o, exp.append, 1)
        await external("use")

    await G(ct(s(), name="s"))
    await asyncio.sleep(0)
    hs.always(1 not in live and exp == [1], "ttl", "m", len(exp))


@prog("w")
async def finally_assert_ticker():
    """A service that ticks for ever; its finally checks it only stops when cancelled."""
    n = 0
    c = False

    async def w():
        nonlocal n, c
        try:
            while True:
                await asyncio.sleep(1)
                n += 1
        except CE:
            c = True
            raise
        finally:
            hs.always(c, "tick.only_cancelled", "m")

    t = ct(w(), name="w")
    await asyncio.sleep(10)
    t.cancel()
    await G(t)
    hs.always(c, "tick", "m")
