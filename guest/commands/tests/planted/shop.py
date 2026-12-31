#!/usr/bin/env python3
"""A shop's stock in one SQLite file, with two bugs put in on purpose. SHOP=fixed takes them out.

  shop.py new | sell | cancel | count | check

1. `cancel` of an order that was cancelled already gives its goods back again: it needs two cancels with no sale between.
2. `sell` reads the stock and writes it back in a second step: it needs two sales side by side."""
import os
import sqlite3
import sys
import time

FIXED = os.environ.get("SHOP") == "fixed"
START = 1000


def main(what):
    db = sqlite3.connect(os.environ["SHOP_DB"], timeout=30, isolation_level=None)
    if what == "new":
        db.executescript(f"CREATE TABLE stock(n INTEGER); INSERT INTO stock VALUES({START});"
                         "CREATE TABLE orders(id INTEGER PRIMARY KEY, live INTEGER);")
    elif what == "sell":
        db.execute("BEGIN IMMEDIATE" if FIXED else "BEGIN DEFERRED")
        (n,) = db.execute("SELECT n FROM stock").fetchone()
        if not FIXED:
            db.execute("COMMIT")
            time.sleep(0.002)
            db.execute("BEGIN IMMEDIATE")
        db.execute("UPDATE stock SET n = ?", (n - 1,))
        db.execute("INSERT INTO orders(live) VALUES(1)")
        db.execute("COMMIT")
    elif what == "cancel":
        db.execute("BEGIN IMMEDIATE")
        last = db.execute("SELECT id, live FROM orders ORDER BY id DESC LIMIT 1").fetchone()
        if last and (last[1] or not FIXED):
            db.execute("UPDATE orders SET live = 0 WHERE id = ?", (last[0],))
            db.execute("UPDATE stock SET n = n + 1")
        db.execute("COMMIT")
    elif what == "count":
        db.execute("SELECT count(*) FROM orders").fetchone()
    else:
        (n,), (sold,) = (db.execute(q).fetchone() for q in
                         ("SELECT n FROM stock", "SELECT count(*) FROM orders WHERE live = 1"))
        if n + sold != START:
            sys.exit(f"error: {n} in stock and {sold} sold do not make {START}")


main(sys.argv[1])
