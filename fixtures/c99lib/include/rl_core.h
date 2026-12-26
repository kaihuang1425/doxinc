/**
 * @file rl_core.h
 * @brief Status codes, entries and version macros shared by every ring log.
 *
 * Include rl_buffer.h to get the buffer API as well.
 */
#ifndef RL_CORE_H
#define RL_CORE_H

/* Build-time knobs. The Doxyfile sets all of these through PREDEFINED, so the
 * fallbacks below must never reach the generated documentation. */
#ifndef RL_COUNT_T
#define RL_COUNT_T unsigned long
#endif
#ifndef RL_DEPRECATED
#define RL_DEPRECATED(msg) __attribute__((deprecated(msg)))
#endif

/**
 * Integer type of every slot index.
 *
 * It expands inside the declarations of rl_buffer.h.
 */
#define RL_INDEX_T unsigned int

/** Time in microseconds since the log was opened. See rl_format_stamp(). */
typedef unsigned long rl_stamp;

/** What a full buffer does with a new entry. */
enum rl_policy {
    RL_KEEP_OLD, /**< Refuse the new entry. */
    RL_KEEP_NEW  /**< Replace the oldest entry. */
};

/**
 * @defgroup rl_core Core types
 * @brief Types and helpers that do not need a buffer.
 *
 * The buffer itself lives in rl_buffer.h.
 * @{
 */

/**
 * Packs a version into one comparable integer.
 *
 * Example: RL_VERSION_ENCODE(1, 2) is greater than RL_VERSION_ENCODE(1, 1).
 *
 * @param major Major version, 0 to 255.
 * @param minor Minor version, 0 to 255.
 * @return The packed version, `(major << 8) | minor`.
 */
#define RL_VERSION_ENCODE(major, minor) (((major) << 8) | (minor))

/** Result of a ring log call. */
enum rl_status {
    RL_OK = 0,         /**< The call succeeded. */
    RL_ERR_FULL = -1,  /**< No free slot: count >= capacity && policy < 1. */
    RL_ERR_ARG = -22,  /**< An argument was "bad", e.g. a null pointer. */
    RL_AGAIN           /**< Follows #RL_ERR_ARG, so its value is -21. */
};

/**
 * One logged entry.
 *
 * Entries are copied by rl_buffer_push(), so the caller keeps ownership.
 */
typedef struct rl_entry_s {
    rl_stamp stamp;   /**< When it happened, in µs; 0 ≤ stamp. */
    const char *text; /**< UTF-8 text, e.g.\ "naïve café 日本語 𝛼". */
    /** Raw payload bytes. */
    unsigned char data[16];
} rl_entry;

/**
 * Callback run once for each entry.
 *
 * @param[in] entry The entry being visited.
 * @param[in,out] user Pointer given to @ref rl_buffer_visit.
 * @return 0 to continue, any other value to stop.
 */
typedef int rl_visit_fn(const rl_entry *entry, void *user);

/**
 * Names a status code.
 *
 * @param status Value returned by rl_buffer_push() or another call.
 * @return A static string such as "RL_OK", never null.
 */
const char *rl_status_text(enum rl_status status);

/** @} */

/**
 * Callback told about each entry that is dropped.
 *
 * @param[in] entry The entry about to be overwritten.
 */
typedef void (*rl_drop_fn)(const rl_entry *entry);

/** Smaller of two counts; this header only declares it. */
static unsigned int rl_min(unsigned int a, unsigned int b);

#endif /* RL_CORE_H */
