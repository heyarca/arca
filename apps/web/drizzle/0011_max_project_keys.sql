-- Apply with psql after 0009_arca_max.sql. Project slugs are account-scoped.
ALTER TABLE max_projects
  DROP CONSTRAINT max_projects_pkey,
  ADD CONSTRAINT max_projects_pkey PRIMARY KEY (user_id, id);
