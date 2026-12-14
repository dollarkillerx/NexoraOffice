-- Aster Office Web: presentations. A version of a presentation keeps the
-- ids of its slides and shapes, which its .pptx file cannot hold (a file
-- numbers slides and shapes its own way and gives a shape added here the
-- next free number). One list per slide, in slide order: the slide's id,
-- then the ids of its own shapes in drawing order (a JSON list of lists of
-- numbers). Versions of other kinds keep an empty list, and so does
-- everything that exists before this file ran.

alter table versions add column slide_ids jsonb not null default '[]'::jsonb;
