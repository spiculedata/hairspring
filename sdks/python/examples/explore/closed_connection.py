"""(b) A closed connection that never wakes the next waiter.

A pool with one connection. When a connection is returned closed, `release` throws it away and forgets that someone
is waiting. The server's reply to the user and the server dropping the connection are outside events that can arrive in
either order (`external` models them), so a search over seeds finds the order that closes the connection first.

    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/closed_connection.py:buggy --seeds 50     # finds it
    PYTHONPATH=sdks/python/src python3 -m hairspring.explore sdks/python/examples/explore/closed_connection.py:fixed --seeds 50     # quiet
"""

from __future__ import annotations

import asyncio
from collections import deque

from hairspring.explore import external


class Connection:
    def __init__(self) -> None:
        self.closed = False


class Pool:
    def __init__(self) -> None:
        self._free: list[Connection] = [Connection()]
        self._waiters: deque[asyncio.Future[Connection]] = deque()

    async def acquire(self) -> Connection:
        if self._free:
            return self._free.pop()
        waiter = asyncio.get_running_loop().create_future()
        self._waiters.append(waiter)
        return await waiter

    def release(self, conn: Connection) -> None:
        if conn.closed:
            return  # BUG: a waiter may be queued, and nothing will ever wake it
        self._give(conn)

    def _give(self, conn: Connection) -> None:
        while self._waiters:
            waiter = self._waiters.popleft()
            if not waiter.done():
                waiter.set_result(conn)
                return
        self._free.append(conn)


class FixedPool(Pool):
    def release(self, conn: Connection) -> None:
        self._give(Connection() if conn.closed else conn)  # replace a dead connection, then wake the next waiter


async def _scenario(pool: Pool) -> None:
    async def user() -> None:
        conn = await pool.acquire()
        await external("server reply")
        pool.release(conn)

    async def second_user() -> None:
        conn = await pool.acquire()
        pool.release(conn)

    async def peer(conn_holder: list[Connection]) -> None:
        await external("server drops the connection")
        conn_holder[0].closed = True

    conn_holder = list(pool._free)
    tasks = [asyncio.create_task(user()), asyncio.create_task(peer(conn_holder)), asyncio.create_task(second_user())]
    await asyncio.gather(*tasks)


async def buggy() -> None:
    await _scenario(Pool())


async def fixed() -> None:
    await _scenario(FixedPool())
