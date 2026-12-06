-- A media write registers every object key here before its first upload and
-- removes the rows in the transaction that commits the object's metadata. Rows
-- left by a process that exited in between are handed to the cleanup job once
-- they are older than any upload can run ('abandoned_upload'), and so are the
-- rows of a write that failed. The job never deletes a 'pending_upload' row's
-- object, and a write whose row was handed over cannot commit.
ALTER TABLE public.media_object_cleanup
    DROP CONSTRAINT media_object_cleanup_reason_valid;

ALTER TABLE public.media_object_cleanup
    ADD CONSTRAINT media_object_cleanup_reason_valid CHECK (
        media_object_cleanup_reason IN (
            'superseded_profile_picture',
            'profile_picture_history_pruned',
            'profile_picture_deleted',
            'deleted_photograph_image',
            'deleted_photograph_thumbnail',
            'deleted_wasm_thumbnail',
            'superseded_wasm_thumbnail',
            'pending_upload',
            'abandoned_upload'
        )
    );
