pub const MAX_NODES: usize = 200;
pub const MAX_EDGES: usize = 400;
pub const MAX_STROKES: usize = 500;
pub const MAX_STROKE_POINTS: usize = 2000;
pub const MAX_FIELD_KEYS: usize = 32;
pub const MAX_KEY_LEN: usize = 64;
pub const MAX_FIELD_CHARS: usize = 20_000;
pub const MAX_TITLE: usize = 160;
pub const MAX_GRAPH_BYTES: usize = 1024 * 1024;
pub const MAX_COORD: f64 = 1_000_000.0;
pub const MAX_SIZE: f64 = 100_000.0;
pub const MAX_INPUT: usize = 32_000;
pub const MAX_PASSES: i64 = 20;
pub const NOTE_TONES: [&str; 6] = ["yellow", "green", "blue", "violet", "orange", "gray"];
pub const SHAPES: [&str; 4] = ["rectangle", "ellipse", "diamond", "triangle"];
pub const ALIGNS: [&str; 3] = ["leading", "center", "trailing"];
pub const MAX_PHASE_TITLE: usize = 80;
pub const MAX_DESCRIPTION: usize = 2_000;
pub const MAX_SCRIPT_CHARS: usize = 524_288;
/// Parser nesting. Deeper source is rejected before the recursive parser runs.
pub const SCRIPT_PARSE_DEPTH: usize = 64;
pub const MAX_TEXT: usize = 32_000;
pub const MAX_SCRIPT_CALLS: i64 = 1_000;
pub const MAX_PARALLEL: usize = 4_096;
/// Nested calls in one slice, including the host's own depth walk.
pub const SCRIPT_RECURSION_LIMIT: usize = 512;
/// Boa's operand stack, not the operating-system stack.
pub const SCRIPT_STACK_LIMIT: usize = 10_240;
/// Object and array nesting accepted from a script value.
pub const SCRIPT_JSON_DEPTH: usize = 32;
pub const MAX_ERROR_CHARS: usize = 500;
