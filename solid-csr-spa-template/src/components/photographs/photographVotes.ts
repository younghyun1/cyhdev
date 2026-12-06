import type { VoteState } from "../../generated";

/** Vote totals and the visitor's own vote as shown, ahead of the server's answer. */
export interface OptimisticVote {
  readonly up: number;
  readonly down: number;
  /** 0 is an upvote, 1 a downvote, 2 no vote. */
  readonly vs: VoteState;
}

/** True when the press takes back the vote the visitor already cast in that direction. */
export function isRescinding(current: OptimisticVote, isUpvote: boolean): boolean {
  return (isUpvote && current.vs === 0) || (!isUpvote && current.vs === 1);
}

/** The totals and the visitor's vote after one press of an arrow. */
export function applyVote(current: OptimisticVote, isUpvote: boolean): OptimisticVote {
  let up = current.up;
  let down = current.down;
  if (isRescinding(current, isUpvote)) {
    if (isUpvote) up -= 1;
    else down -= 1;
    return { up, down, vs: 2 };
  }
  if (current.vs === 0) up -= 1;
  if (current.vs === 1) down -= 1;
  if (isUpvote) up += 1;
  else down += 1;
  return { up, down, vs: isUpvote ? 0 : 1 };
}
