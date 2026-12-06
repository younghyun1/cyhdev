-- The previous schema cannot hold these rows, and dropping them would leave
-- their objects in the bucket with nothing naming them. Refuse until the cleanup
-- job has deleted the abandoned uploads and no upload is in flight.
DO $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM public.media_object_cleanup
        WHERE media_object_cleanup_reason IN ('pending_upload', 'abandoned_upload')
    )
    THEN
        RAISE EXCEPTION USING
            ERRCODE = 'object_not_in_prerequisite_state',
            MESSAGE = 'cannot roll back pending media uploads while the cleanup ledger holds upload rows',
            HINT = 'Stop uploads and let the media cleanup job delete abandoned uploads first.';
    END IF;
END
$$;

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
            'superseded_wasm_thumbnail'
        )
    );
