/** @file cond.h
 *  @brief One declaration depends on the damaged setting.
 */

#if DC_ON
/** Present when DC_ON is 1. */
int cond_on(void);
#endif
