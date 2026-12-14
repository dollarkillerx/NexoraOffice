-- Aster Office Web: Word documents. A version of a Word document keeps the
-- ids of the blocks in its file, in document order (a JSON list of
-- strings), next to the number the next id is made from (`next_id`, which
-- a sheet's versions use for sheet ids). Versions of other kinds keep an
-- empty list. Everything that exists before this file ran gets the empty
-- list.

alter table versions add column block_ids jsonb not null default '[]'::jsonb;
