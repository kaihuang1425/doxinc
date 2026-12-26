/**
 * @file rl_format.h
 * @brief Optional text formatting for entries.
 */
#ifndef RL_FORMAT_H
#define RL_FORMAT_H

#include "rl_core.h"

/**
 * Writes a time stamp as text.
 *
 * @param[in] stamp Value taken from an #rl_entry.
 * @param[out] out Receives the text.
 * @param[in] size Size of @p out in bytes.
 * @return #RL_OK, or #RL_ERR_ARG if @p out is too small.
 */
enum rl_status rl_format_stamp(rl_stamp stamp, char *out, unsigned int size);

#endif /* RL_FORMAT_H */
