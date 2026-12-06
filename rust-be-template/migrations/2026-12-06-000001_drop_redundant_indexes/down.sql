CREATE INDEX i18n_strings_i18n_string_reference_key_idx
    ON public.i18n_strings USING btree (i18n_string_reference_key);
CREATE INDEX idx_user_profile_picture_user_id
    ON public.user_profile_pictures USING btree (user_id);
CREATE INDEX idx_subdivision_country
    ON public.iso_country_subdivision USING btree (country_code);
CREATE INDEX idx_comment_votes_user_id ON public.comment_votes USING btree (user_id);
CREATE INDEX idx_role_permissions_role_id ON public.role_permissions USING btree (role_id);

CREATE INDEX idx_user_roles_user_id ON public.user_roles USING btree (user_id);
CREATE INDEX idx_permissions_permission_name ON public.permissions USING btree (permission_name);
CREATE INDEX idx_roles_role_name ON public.roles USING btree (role_name);
