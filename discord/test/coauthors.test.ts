// Only a Co-authored-by line with GitHub's numeric noreply address names a co-author, by its numeric id.
import assert from "node:assert/strict";
import { coAuthorIds } from "../src/coauthors.ts";

assert.deepEqual(coAuthorIds([
  "feat: x\n\nCo-authored-by: A <12+a@users.noreply.github.com>",
  "co-authored-by: B b <34+b-b@users.noreply.github.com>  ",
  "Co-authored-by: A again <12+a@users.noreply.github.com>",
  "Co-authored-by: A with a zero <012+a@users.noreply.github.com>",
  "Co-authored-by: old <c@users.noreply.github.com>",
  "Co-authored-by: email <56+d@example.com>",
  "Co-authored-by: Claude <noreply@anthropic.com>",
  "Says Co-authored-by: E <78+e@users.noreply.github.com>",
  "Co-authored-by: F <90+f@users.noreply.github.com.evil>",
  "Co-authored-by: G <1+g@users.noreply.github.com> trailing",
].join("\n")), ["12", "34"]);
assert.deepEqual(coAuthorIds(""), []);
