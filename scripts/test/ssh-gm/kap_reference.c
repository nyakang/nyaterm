/* Public deterministic test scalars only. Compile alongside openEuler kexsm2.c. */
#include <openssl/ec.h>
#include <openssl/evp.h>
#include <openssl/bn.h>
#include <stdio.h>
#include <string.h>
int SM2KAP_compute_key(void *, size_t, const EC_POINT *, const EC_KEY *, int);
static EC_KEY *key(unsigned long scalar) {
    EC_KEY *k = EC_KEY_new_by_curve_name(NID_sm2);
    BIGNUM *d = BN_new(); BN_set_word(d, scalar);
    EC_POINT *p = EC_POINT_new(EC_KEY_get0_group(k));
    EC_POINT_mul(EC_KEY_get0_group(k), p, d, NULL, NULL, NULL);
    EC_KEY_set_private_key(k, d); EC_KEY_set_public_key(k, p);
    BN_free(d); EC_POINT_free(p); return k;
}
int main(void) {
    EC_KEY *a=key(1), *b=key(2); unsigned char x[32], y[32];
    if(SM2KAP_compute_key(x,32,EC_KEY_get0_public_key(b),a,0)!=32 ||
       SM2KAP_compute_key(y,32,EC_KEY_get0_public_key(a),b,1)!=32 || memcmp(x,y,32)) return 1;
    for(int i=0;i<32;i++) printf("%02x",x[i]); puts("");
    EC_KEY_free(a); EC_KEY_free(b); return 0;
}
