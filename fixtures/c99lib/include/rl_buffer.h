/**
 * @file rl_buffer.h
 * @brief Fixed-size ring buffer of log entries.
 */
#ifndef RL_BUFFER_H
#define RL_BUFFER_H

#include "rl_core.h"

/**
 * @brief A ring buffer over storage owned by the caller.
 *
 * Set it up with rl_buffer_init() before any other call.
 */
typedef struct rl_buffer {
    rl_entry *slots;     /**< Storage for the entries. */
    RL_INDEX_T capacity; /**< Number of slots, > 0. */
    RL_INDEX_T head;     /**< Next slot to write; see rl_buffer_push(). */
} rl_buffer;

/**
 * @brief Prepares a buffer.
 *
 * Nothing is allocated. The storage must outlive @p buf.
 *
 * @param[out] buf Buffer to set up.
 * @param[in] slots Storage for @p capacity entries.
 * @param[in] capacity Number of slots, > 0.
 * @return #RL_OK, or #RL_ERR_ARG if a pointer is null.
 * @see rl_buffer_push
 */
enum rl_status rl_buffer_init(rl_buffer *buf, rl_entry *slots,
                              RL_INDEX_T capacity);

/**
 * Appends a copy of an entry.
 *
 * Call @ref rl_buffer_init first. When the buffer is full and @p policy is
 * #RL_KEEP_OLD the result is #RL_ERR_FULL & nothing changes.
 *
 * @param[in,out] buf Target buffer.
 * @param[in] entry Entry to copy.
 * @param policy What to do when the buffer is full.
 * @return A status; rl_status_text() turns it into text.
 */
enum rl_status rl_buffer_push(rl_buffer *buf, const rl_entry *entry,
                              enum rl_policy policy);

/**
 * Visits every entry, oldest first.
 *
 * @ingroup rl_core
 * @param[in] buf Buffer to walk.
 * @param[in] visit Called once per entry.
 * @param[in,out] user Passed through to @p visit unchanged.
 * @return The first non-zero value returned by @p visit, or 0.
 */
int rl_buffer_visit(const rl_buffer *buf, rl_visit_fn *visit, void *user);

/**
 * Sets the function told about dropped entries.
 *
 * @param[in,out] buf Buffer to change.
 * @param[in] drop New callback, or null for none.
 */
void rl_buffer_on_drop(rl_buffer *buf, rl_drop_fn drop);

/** Returns the slot that the next rl_buffer_push() call fills. */
RL_INDEX_T rl_buffer_next(const rl_buffer *buf);

/** Counts the stored entries. */
RL_COUNT_T rl_buffer_count(const rl_buffer *buf);

/**
 * Empties the buffer.
 *
 * Kept for old callers. Use rl_buffer_init() instead.
 *
 * @param buf Buffer to empty.
 */
RL_DEPRECATED("use rl_buffer_init")
void rl_buffer_clear(rl_buffer *buf);

#if RL_HAVE_STATS
/** Counts the entries dropped since rl_buffer_init(). */
unsigned long rl_buffer_dropped(const rl_buffer *buf);
#else
/** Stands in for the statistics call in builds without statistics. */
int rl_buffer_no_stats(void);
#endif

#if RL_API_LEVEL >= 3
/** Moves a buffer to new storage of the same capacity. */
void rl_buffer_rebase(rl_buffer *buf, rl_entry *slots);
#endif

/** Smaller of two counts, defined here for the inline helpers. */
static inline unsigned int rl_min(unsigned int a, unsigned int b)
{
    return a < b ? a : b;
}

#endif /* RL_BUFFER_H */
