"""Correct programs written separately from the explorer (21). None has a bug, and each passes on the stock loop, so no
search may report anything in any of them. `PROGS` maps a name to the scenario; a program with a task named "t" is also cancelled
at every suspension point of that task."""

import asyncio
import contextvars
import contextlib
import time
import weakref
import hairspring as hs
from hairspring.explore import external

G = lambda *a: asyncio.gather(*a, return_exceptions=True)  # noqa: E731
ct = asyncio.create_task


async def bounded_queue():
    q = asyncio.Queue(2)
    got = []

    async def prod(b):
        for i in range(4):
            await q.put((b, i))

    async def cons():
        while True:
            x = await q.get()
            try:
                got.append(x)
                hs.always(q.qsize() <= 2, "bq.size", "x")
                await asyncio.sleep(0.01)
            finally:
                q.task_done()

    c = ct(cons())
    p = [ct(prod(0), name="t"), ct(prod(1))]
    await G(*p)
    await q.join()
    c.cancel()
    await G(c)
    hs.always([x for x in got if x[0] == 1] == [(1, i) for i in range(4)], "bq.order", "x")


async def nested_tg():
    log = []

    async def leaf(n):
        try:
            await asyncio.sleep(0.1 * n)
        finally:
            log.append(n)

    async def outer():
        async with asyncio.TaskGroup() as a:
            a.create_task(leaf(1))
            async with asyncio.TaskGroup() as b:
                b.create_task(leaf(2))
                b.create_task(leaf(3))
            hs.always(2 in log and 3 in log, "tg.inner", "x")

    t = ct(outer(), name="t")
    await G(t)
    hs.always(len(asyncio.all_tasks()) == 1, "tg.none", "x")


async def timeout_in_waitfor():
    async def inner():
        try:
            async with asyncio.timeout(1):
                await asyncio.sleep(50)
        except TimeoutError:
            return "in"

    async def c():
        try:
            r = await asyncio.wait_for(inner(), 5)
        except TimeoutError:
            r = "out"
        hs.always(r in ("in", "out"), "to", "x")
        hs.always(asyncio.current_task().cancelling() == 0, "to.c", "x")

    await G(ct(c(), name="t"))


async def cond_many():
    c = asyncio.Condition()
    items = []
    got = []

    async def w(i):
        async with c:
            await c.wait_for(lambda: items)
            got.append(items.pop())

    async def p():
        for i in range(4):
            async with c:
                items.append(i)
                c.notify(1)
            await asyncio.sleep(0.05)

    ts = [ct(w(i), name="t" if i == 1 else f"w{i}") for i in range(4)]
    await asyncio.sleep(0.01)
    await G(ct(p()), *[t for t in ts])
    hs.always(len(got) >= 3, "cond", "x", len(got))


async def shielded_cleanup():
    closed = []

    async def close():
        await asyncio.sleep(0.1)
        closed.append(1)

    inner = []

    async def w():
        try:
            await asyncio.sleep(1)
        finally:
            k = ct(close())
            inner.append(k)
            await asyncio.shield(k)

    await G(ct(w(), name="t"))
    await G(*inner)
    hs.always(closed == [1], "sh", "x")


async def asyncgen():
    log = []

    async def g():
        try:
            for i in range(3):
                yield i
                await asyncio.sleep(0.01)
        finally:
            await asyncio.sleep(0)
            log.append("c")

    async def w():
        async with contextlib.aclosing(g()) as it:
            async for x in it:
                await asyncio.sleep(0)

    t = ct(w(), name="t")
    await G(t)
    hs.always(t.cancelled() or log == ["c"], "ag", "x")


async def ctx_cleanup():
    pool = [1]

    @contextlib.asynccontextmanager
    async def conn():
        x = pool.pop()
        try:
            yield x
        finally:
            pool.append(x)

    async def w():
        async with conn():
            await external("io")
            await asyncio.sleep(0)

    await G(ct(w(), name="t"))
    hs.always(pool == [1], "ctx", "x")


async def later_chain():
    loop = asyncio.get_running_loop()
    f = loop.create_future()
    seen = []

    def step(n):
        seen.append((n, loop.time()))
        if n == 5:
            f.set_result(None)
        else:
            loop.call_later(0.1, step, n + 1)

    loop.call_later(0.1, step, 0)
    await f
    assert [a for a, _ in seen] == list(range(6)) and all(b[1] - a[1] >= 0.1 - 1e-6 for a, b in zip(seen, seen[1:])), (
        seen
    )


async def eager():
    log = []

    async def w(n):
        log.append(n)
        await asyncio.sleep(0)
        log.append(n)

    a = asyncio.Task(w(1), loop=asyncio.get_running_loop(), eager_start=True)
    assert log == [1]
    await a
    assert log == [1, 1]


async def ties():
    loop = asyncio.get_running_loop()
    w = loop.time() + 1
    s = []
    for i in range(2):
        loop.call_at(w, s.append, i)
    loop.call_at(w - 0.5, s.append, 9)
    await asyncio.sleep(2)
    assert s == [9, 0, 1], s


async def ctxvars():
    v = contextvars.ContextVar("v", default=0)

    async def w(i):
        v.set(i)
        await asyncio.sleep(0.01)
        await external("x")
        assert v.get() == i

    await asyncio.gather(*(w(i) for i in range(4)))
    assert v.get() == 0


async def runner_shutdown():
    done = []

    async def svc(i):
        try:
            await asyncio.Event().wait()
        finally:
            done.append(i)

    ts = [ct(svc(i), name="t" if i == 1 else f"s{i}") for i in range(3)]  # noqa: F841
    await asyncio.sleep(1)
    o = [t for t in asyncio.all_tasks() if t is not asyncio.current_task()]
    [t.cancel() for t in o]
    await G(*o)
    hs.always(sorted(done) == [0, 1, 2], "run", "x")


async def as_comp():
    async def w(i):
        await external("a")
        return i

    r = [await f for f in asyncio.as_completed([w(i) for i in range(5)])]
    assert sorted(r) == list(range(5))


async def barrier():
    b = asyncio.Barrier(3)
    n = []

    async def w():
        await b.wait()
        n.append(1)

    await asyncio.gather(w(), w(), w())
    assert len(n) == 3


async def stream_feed():
    r = asyncio.StreamReader()

    async def f():
        for p in (b"a", b"b\n", b"c\n"):
            await external("p")
            r.feed_data(p)
        r.feed_eof()

    t = ct(f())
    assert await r.readline() == b"ab\n"
    assert await r.readline() == b"c\n"
    await t


async def graceful_stop():
    closed = []

    async def w():
        try:
            await asyncio.sleep(100)
        finally:
            await asyncio.sleep(0.1)
            closed.append(1)

    t = ct(w(), name="t")
    await asyncio.sleep(1)
    t.cancel()
    await G(t)
    hs.always(closed == [1], "graceful", "x")


async def bg_at_exit():
    async def w():
        ok = False
        try:
            await asyncio.sleep(100)
        finally:
            try:
                await asyncio.sleep(0.1)
                ok = True
            finally:
                hs.always(ok, "bg", "x")

    t = ct(w(), name="t")  # noqa: F841
    await asyncio.sleep(0)


async def long_timeout():
    q = asyncio.Queue()

    async def p():
        await asyncio.sleep(0)
        q.put_nowait(1)

    t = ct(p())
    async with asyncio.timeout(600):
        assert await q.get() == 1
    await t


async def mono_vs_loop():
    d = asyncio.get_running_loop().time() - time.monotonic()
    assert abs(d) < 60, d


async def agen_shutdown():
    log = []

    async def g():
        try:
            yield 1
            yield 2
        finally:
            log.append("c")

    it = g()
    await it.__anext__()
    await asyncio.get_running_loop().shutdown_asyncgens()
    assert log == ["c"], log


async def weak():
    class O:  # noqa: E742
        pass

    async def mk():
        return O()

    t = ct(mk())
    o = await t
    r = weakref.ref(o)
    del o, t
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    assert r() is None


PROGS = {
    k: v
    for k, v in list(globals().items())
    if asyncio.iscoroutinefunction(v) and getattr(v, "__module__", "") == __name__ and k != "external"
}
