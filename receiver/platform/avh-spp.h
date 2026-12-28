/* Integration contract for the Bluetooth application on AVH 8.11.
 * Call only within the Bluetooth stack's existing event/authorization flow.
 * All addresses in conventional display order (most significant octet first).
 */
#ifndef AVH_SPP_H
#define AVH_SPP_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
enum avh_profile {AVH_IAP=3, AVH_CARPLAY=4, AVH_ANDROID=8};
enum avh_trust {AVH_PAIRED=1, AVH_ENCRYPTED=2, AVH_USER_AUTHORIZED=4};
struct avh_connected {uint8_t selected, trust, local[6], remote[6];};
int avh_spp_register(uint8_t selected);
int avh_spp_open(const struct avh_connected *authorized_connection);
int avh_spp_receive(int session_fd, const uint8_t *data, uint16_t len);
int avh_spp_transmit(int session_fd, uint8_t spp_handle);
/* For stack versions that export a raw pseudo-terminal, run on a dedicated
 * worker instead of using the two data callbacks. Both descriptors are
 * borrowed until return. The authorized serial port must be nonblocking.
 * Shut down the session socket before joining the worker on disconnect. */
int avh_spp_relay(int session_fd, int authorized_serial_fd);
void avh_spp_close(int session_fd);
#ifdef __cplusplus
}
#endif
#endif
