-- Each of these repeats an index its table already has, so it only adds a
-- second index write to every row change. No query, constraint, or foreign key
-- names any of them, and the wider index serves the same lookups.

-- Plain copies of the unique constraints declared with their tables.
DROP INDEX public.idx_roles_role_name;
DROP INDEX public.idx_permissions_permission_name;
DROP INDEX public.idx_user_roles_user_id;

-- Leading columns of a wider index on the same table: the role and permission
-- pair, the user and comment vote pair, the country and subdivision pair, the
-- profile picture history order, and the UI text natural key.
DROP INDEX public.idx_role_permissions_role_id;
DROP INDEX public.idx_comment_votes_user_id;
DROP INDEX public.idx_subdivision_country;
DROP INDEX public.idx_user_profile_picture_user_id;
DROP INDEX public.i18n_strings_i18n_string_reference_key_idx;
