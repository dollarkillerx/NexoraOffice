-- Aster Office Web: documents have a kind. Everything that exists before
-- this file ran is a spreadsheet; the table keeps its name (it holds every
-- kind of document now, and a rename would only be churn).

alter table workbooks add column kind text not null default 'sheet';
