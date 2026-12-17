"""Tiny inventory service."""
from dataclasses import dataclass
import json


@dataclass
class Item:
    name: str
    qty: int = 0
    price: float = 9.99


def load(path: str) -> list[Item]:
    # read items from a JSON file
    with open(path) as f:
        return [Item(**row) for row in json.load(f)]


if __name__ == "__main__":
    items = load("stock.json")
    print(f"{len(items)} items, total {sum(i.qty for i in items)}")
