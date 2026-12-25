-- One table of vectors per embedding model and vector size, each with its own nearest-neighbour index
-- (see docs/architecture/ai.md). The id is the table's name (`ai_vec_...`). The kernel makes the table when a
-- model is first used, and then moves that model's rows out of `ai_chunk`, which it no longer writes to.
DEFINE TABLE IF NOT EXISTS ai_space;
DEFINE FIELD IF NOT EXISTS model ON TABLE ai_space TYPE string;
DEFINE FIELD IF NOT EXISTS dimension ON TABLE ai_space TYPE int;
DEFINE FIELD IF NOT EXISTS date_created ON TABLE ai_space TYPE datetime DEFAULT time::now();
