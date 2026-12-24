#!/usr/bin/env python3
"""Prints how many lines with text standard input has: python3 tools/trial-count.py"""

import sys

print(sum(1 for line in sys.stdin if line.strip()))

# The trial ends here.
