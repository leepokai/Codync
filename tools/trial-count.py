#!/usr/bin/env python3
"""Prints how many lines standard input has: python3 tools/trial-count.py"""

import sys

print(sum(1 for _ in sys.stdin))
