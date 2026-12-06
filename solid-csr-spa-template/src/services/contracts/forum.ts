import { contractApi } from "../account_api";
import type {
  CreateForumReplyRequest,
  CreateForumTopicRequest,
  DeleteForumContentRequest,
  ForumModerationAuditCursor,
  ForumNotificationCursor,
  ForumReplyCursor,
  ForumTopicCursor,
  ModerateForumReplyRequest,
  ModerateForumTopicRequest,
  UpdateForumReplyRequest,
  UpdateForumTopicRequest,
} from "./forum_types";

// A keyset cursor is spread into the query as a unit: every field or none.
export const forumApi = {
  capabilities: () => contractApi.forumCapabilities(),
  topics: (search: string, cursor: ForumTopicCursor | null, limit = 25) =>
    contractApi.listForumTopics({
      query: {
        limit,
        search: search.trim() || undefined,
        ...(cursor ?? {}),
      },
    }),
  topic: (topicId: string, cursor: ForumReplyCursor | null, limit = 50) =>
    contractApi.getForumTopic({
      path: { topic_id: topicId },
      query: { reply_limit: limit, ...(cursor ?? {}) },
    }),
  createTopic: (body: CreateForumTopicRequest) =>
    contractApi.createForumTopic({ body }),
  updateTopic: (topicId: string, body: UpdateForumTopicRequest) =>
    contractApi.updateForumTopic({ body, path: { topic_id: topicId } }),
  deleteTopic: (topicId: string, body: DeleteForumContentRequest) =>
    contractApi.deleteForumTopic({ body, path: { topic_id: topicId } }),
  createReply: (topicId: string, body: CreateForumReplyRequest) =>
    contractApi.createForumReply({ body, path: { topic_id: topicId } }),
  updateReply: (replyId: string, body: UpdateForumReplyRequest) =>
    contractApi.updateForumReply({ body, path: { reply_id: replyId } }),
  deleteReply: (replyId: string, body: DeleteForumContentRequest) =>
    contractApi.deleteForumReply({ body, path: { reply_id: replyId } }),
  subscribe: (topicId: string) =>
    contractApi.subscribeForumTopic({ path: { topic_id: topicId } }),
  unsubscribe: (topicId: string) =>
    contractApi.unsubscribeForumTopic({ path: { topic_id: topicId } }),
  notifications: (cursor: ForumNotificationCursor | null, limit = 50) =>
    contractApi.listForumNotifications({
      query: { limit, ...(cursor ?? {}) },
    }),
  readNotification: (notificationId: string) =>
    contractApi.markForumNotificationRead({
      path: { notification_id: notificationId },
    }),
  moderateTopic: (topicId: string, body: ModerateForumTopicRequest) =>
    contractApi.moderateForumTopic({ body, path: { topic_id: topicId } }),
  moderateReply: (replyId: string, body: ModerateForumReplyRequest) =>
    contractApi.moderateForumReply({ body, path: { reply_id: replyId } }),
  moderationAudit: (cursor: ForumModerationAuditCursor | null, limit = 50) =>
    contractApi.listForumModerationAudit({
      query: { limit, ...(cursor ?? {}) },
    }),
} as const;

export type * from "./forum_types";
