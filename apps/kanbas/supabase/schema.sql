-- Kanbas cloud sync schema for Supabase. Run once in the project's SQL Editor.
--
-- Each synced item is a "unit": a board (its columns, cards and tags as JSON) or a card's canvas
-- (metadata here, the .figcraft file in the `kanbas-docs` storage bucket). Every row and file is
-- owned by the signed-in user and only that user can read or change it (row level security).

create table if not exists public.kanbas_units (
    user_id    uuid    not null default auth.uid() references auth.users (id) on delete cascade,
    id         text    not null,          -- "board:<board id>" or "doc:<card id>"
    kind       text    not null,          -- "board" | "doc"
    updated_at bigint  not null,          -- milliseconds since the Unix epoch (last change)
    device     text    not null,          -- which installation wrote it
    deleted    boolean not null default false,
    data       jsonb,                     -- the board; null for docs and deletions
    primary key (user_id, id)
);

alter table public.kanbas_units enable row level security;

-- Newer projects don't grant tables made in the SQL Editor to the API roles: signed-in users need
-- these (row level security below still limits them to their own rows). No access for `anon`.
grant select, insert, update, delete on table public.kanbas_units to authenticated;

drop policy if exists "own units: read" on public.kanbas_units;
drop policy if exists "own units: insert" on public.kanbas_units;
drop policy if exists "own units: update" on public.kanbas_units;
drop policy if exists "own units: delete" on public.kanbas_units;
create policy "own units: read"   on public.kanbas_units for select using (auth.uid() = user_id);
create policy "own units: insert" on public.kanbas_units for insert with check (auth.uid() = user_id);
create policy "own units: update" on public.kanbas_units for update using (auth.uid() = user_id) with check (auth.uid() = user_id);
create policy "own units: delete" on public.kanbas_units for delete using (auth.uid() = user_id);

-- Canvas files: kanbas-docs/<user id>/<card id>.figcraft, private.
insert into storage.buckets (id, name, public)
values ('kanbas-docs', 'kanbas-docs', false)
on conflict (id) do nothing;

drop policy if exists "own docs: read" on storage.objects;
drop policy if exists "own docs: insert" on storage.objects;
drop policy if exists "own docs: update" on storage.objects;
drop policy if exists "own docs: delete" on storage.objects;
create policy "own docs: read" on storage.objects for select
    using (bucket_id = 'kanbas-docs' and (storage.foldername(name))[1] = auth.uid()::text);
create policy "own docs: insert" on storage.objects for insert
    with check (bucket_id = 'kanbas-docs' and (storage.foldername(name))[1] = auth.uid()::text);
create policy "own docs: update" on storage.objects for update
    using (bucket_id = 'kanbas-docs' and (storage.foldername(name))[1] = auth.uid()::text);
create policy "own docs: delete" on storage.objects for delete
    using (bucket_id = 'kanbas-docs' and (storage.foldername(name))[1] = auth.uid()::text);
