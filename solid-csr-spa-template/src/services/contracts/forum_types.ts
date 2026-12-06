/**
 * Forum names used by pages and components. Every one is the generated HTTP
 * type, under the name the forum code reads better with; nothing here
 * describes the wire format a second time.
 */
import type {
  ForumAuthorResponse,
  ForumContentStateResponse,
  ForumModerationActionResponse,
  ForumModerationAuditCursorResponse,
  ForumNotificationCursorResponse,
  ForumNotificationKindResponse,
  ForumNotificationResponse,
  ForumReplyCursorResponse,
  ForumReplyModerationActionRequest,
  ForumReplyResponse,
  ForumTopicAccessStateResponse,
  ForumTopicCursorResponse,
  ForumTopicModerationActionRequest,
  ForumTopicResponse,
} from "../../generated";

export type {
  CreateForumReplyRequest,
  CreateForumTopicRequest,
  DeleteForumContentRequest,
  ForumCapabilitiesResponse,
  ForumModerationAuditItem,
  ForumModerationAuditListResponse,
  ForumModerationResponse,
  ForumNotificationListResponse,
  ForumNotificationReadResponse,
  ForumReplyMutationResponse,
  ForumSubscriptionResponse,
  ForumTopicDetailResponse,
  ForumTopicListResponse,
  ForumTopicMutationResponse,
  ModerateForumReplyRequest,
  ModerateForumTopicRequest,
  UpdateForumReplyRequest,
  UpdateForumTopicRequest,
} from "../../generated";

export type ForumContentState = ForumContentStateResponse;
export type ForumTopicAccessState = ForumTopicAccessStateResponse;
export type ForumNotificationKind = ForumNotificationKindResponse;
export type ForumTopicModerationAction = ForumTopicModerationActionRequest;
export type ForumReplyModerationAction = ForumReplyModerationActionRequest;
export type ForumModerationAction = ForumModerationActionResponse;

export type ForumAuthor = ForumAuthorResponse;
export type ForumTopic = ForumTopicResponse;
export type ForumReply = ForumReplyResponse;
export type ForumNotification = ForumNotificationResponse;

export type ForumTopicCursor = ForumTopicCursorResponse;
export type ForumReplyCursor = ForumReplyCursorResponse;
export type ForumNotificationCursor = ForumNotificationCursorResponse;
export type ForumModerationAuditCursor = ForumModerationAuditCursorResponse;
