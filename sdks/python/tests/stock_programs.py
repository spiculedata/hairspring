"""Correct asyncio programs. None of them has a bug, so no search may report a failure in any of them.

`SCENARIOS` maps a name to (scenario, target): the scenario is an async function with no arguments, and `target` is the
name of a task in it that the cancellation search cancels at every suspension point. Each scenario catches that
cancellation (`gather(..., return_exceptions=True)`), and its properties allow for the target having been cancelled."""

from __future__ import annotations

import asyncio

import hairspring as hs
from hairspring.explore import external


async def fifo() -> None:
    # Correct on every real asyncio loop: call_soon is documented as first in, first out.
    seen: list[int] = []
    loop = asyncio.get_running_loop()
    loop.call_soon(seen.append, 1)
    loop.call_soon(seen.append, 2)
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    assert seen == [1, 2], seen


async def queue_order() -> None:
    out: list[int] = []

    async def w(i: int) -> None:
        out.append(i)

    await asyncio.gather(*(w(i) for i in range(3)))
    assert out == [0, 1, 2], out


async def queue_program() -> None:
    queue: asyncio.Queue[int] = asyncio.Queue()
    got: list[int] = []

    async def producer() -> None:
        for item in range(3):
            await asyncio.sleep(0.1)
            await queue.put(item)

    async def consumer() -> None:
        for _ in range(3):
            got.append(await queue.get())

    await asyncio.gather(
        asyncio.create_task(producer()), asyncio.create_task(consumer(), name="t"), return_exceptions=True
    )
    hs.always(got == [0, 1, 2][: len(got)], "queue.in_order", "items arrive in order", len(got))


async def lock_program() -> None:
    lock = asyncio.Lock()
    state = {"inside": 0, "done": 0}

    async def worker() -> None:
        async with lock:
            state["inside"] += 1
            try:
                hs.always(state["inside"] == 1, "lock.exclusive", "one holder at a time", state["inside"])
                await asyncio.sleep(0.01)
                state["done"] += 1
            finally:
                state["inside"] -= 1

    tasks = [asyncio.create_task(worker(), name="t" if i == 1 else f"w{i}") for i in range(3)]
    await asyncio.gather(*tasks, return_exceptions=True)
    hs.always(not lock.locked(), "lock.released", "the lock is free at the end")
    hs.always(state["done"] >= 2, "lock.others_finish", "the other workers finished", state["done"])


async def semaphore_program() -> None:
    semaphore = asyncio.Semaphore(2)
    state = {"running": 0, "done": 0}

    async def worker() -> None:
        async with semaphore:
            state["running"] += 1
            try:
                hs.always(state["running"] <= 2, "semaphore.limit", "at most two at once", state["running"])
                await asyncio.sleep(0.01)
                state["done"] += 1
            finally:
                state["running"] -= 1

    tasks = [asyncio.create_task(worker(), name="t" if i == 2 else f"w{i}") for i in range(4)]
    await asyncio.gather(*tasks, return_exceptions=True)
    hs.always(state["done"] >= 3, "semaphore.others_finish", "the others finished", state["done"])


async def condition_program() -> None:
    condition = asyncio.Condition()
    flag = {"set": False}
    seen: list[str] = []

    async def waiter(name: str) -> None:
        async with condition:
            await condition.wait_for(lambda: flag["set"])
            seen.append(name)

    async def setter() -> None:
        await asyncio.sleep(0.05)
        async with condition:
            flag["set"] = True
            condition.notify_all()

    tasks = [
        asyncio.create_task(waiter("a")),
        asyncio.create_task(waiter("t"), name="t"),
        asyncio.create_task(setter()),
    ]
    await asyncio.gather(*tasks, return_exceptions=True)
    hs.always("a" in seen, "condition.other_waiter_woken", "the other waiter was woken")


async def event_program() -> None:
    event = asyncio.Event()
    woke: list[str] = []

    async def waiter(name: str) -> None:
        await event.wait()
        woke.append(name)

    async def setter() -> None:
        await asyncio.sleep(0.2)
        event.set()

    tasks = [
        asyncio.create_task(waiter("a")),
        asyncio.create_task(waiter("t"), name="t"),
        asyncio.create_task(setter()),
    ]
    await asyncio.gather(*tasks, return_exceptions=True)
    hs.always("a" in woke, "event.other_waiter_woken", "the other waiter was woken")


async def taskgroup_program() -> None:
    children: list[asyncio.Task[None]] = []

    async def parent() -> None:
        async with asyncio.TaskGroup() as group:
            children.append(group.create_task(asyncio.sleep(0.1)))
            children.append(group.create_task(asyncio.sleep(0.2)))

    await asyncio.gather(asyncio.create_task(parent(), name="t"), return_exceptions=True)
    hs.always(all(child.done() for child in children), "taskgroup.children_done", "no child is left running")


async def gather_program() -> None:
    results: list[str] = []

    async def part(name: str, delay: float) -> None:
        await asyncio.sleep(delay)
        results.append(name)

    async def combined() -> None:
        await asyncio.gather(part("x", 0.1), part("y", 0.1))

    others = [asyncio.create_task(part("z", 0.3))]
    await asyncio.gather(asyncio.create_task(combined(), name="t"), *others, return_exceptions=True)
    hs.always("z" in results, "gather.other_finishes", "the independent task finished")


async def wait_for_program() -> None:
    outcome: list[str] = []

    async def fast() -> str:
        await asyncio.sleep(0.5)
        return "ok"

    async def slow() -> None:
        await asyncio.sleep(5)

    async def caller() -> None:
        outcome.append(await asyncio.wait_for(fast(), 1))
        try:
            await asyncio.wait_for(slow(), 1)
        except TimeoutError:
            outcome.append("timed out")

    await asyncio.gather(asyncio.create_task(caller(), name="t"), return_exceptions=True)
    hs.always(
        outcome == ["ok", "timed out"][: len(outcome)], "wait_for.outcomes", "outcomes are as expected", len(outcome)
    )


async def timeout_program() -> None:
    outcome: list[str] = []

    async def caller() -> None:
        try:
            async with asyncio.timeout(1):
                await asyncio.sleep(2)
        except TimeoutError:
            outcome.append("timed out")

    await asyncio.gather(asyncio.create_task(caller(), name="t"), return_exceptions=True)
    hs.always(outcome in ([], ["timed out"]), "timeout.outcome", "a timeout happens or the task was cancelled")


async def shield_program() -> None:
    state = {"finished": False}

    async def work() -> None:
        await asyncio.sleep(0.3)
        state["finished"] = True

    inner = asyncio.create_task(work())

    async def caller() -> None:
        await asyncio.shield(inner)

    await asyncio.gather(asyncio.create_task(caller(), name="t"), inner, return_exceptions=True)
    hs.always(state["finished"], "shield.inner_finishes", "shielded work completes even if the caller is cancelled")


async def external_program() -> None:
    replies: list[str] = []

    async def ask(name: str) -> None:
        replies.append(await external(name, name))

    await asyncio.gather(asyncio.create_task(ask("a"), name="t"), asyncio.create_task(ask("b")), return_exceptions=True)
    hs.always("b" in replies, "external.other_reply", "the other reply arrived")


SCENARIOS = {
    "queue": (queue_program, "t"),
    "lock": (lock_program, "t"),
    "semaphore": (semaphore_program, "t"),
    "condition": (condition_program, "t"),
    "event": (event_program, "t"),
    "taskgroup": (taskgroup_program, "t"),
    "gather": (gather_program, "t"),
    "wait_for": (wait_for_program, "t"),
    "timeout": (timeout_program, "t"),
    "shield": (shield_program, "t"),
    "external": (external_program, "t"),
}
