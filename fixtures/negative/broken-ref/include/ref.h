/** @file ref.h
 *  @brief Refers to something that does not exist.
 */

/** Opens the device.
 *
 *  Undo it with @ref ref_gone, #ref_gone_too or ref_gone_three().
 */
int ref_open(void);
