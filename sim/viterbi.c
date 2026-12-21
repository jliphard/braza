/* Soft-decision Viterbi decoder for the rate-1/3, constraint-length-7
 * convolutional code with generators 133, 171, 165 (octal).
 *
 * llr: 3*n values, positive meaning "bit is 0"; zero for bits never sent.
 * n:   trellis steps (information bits plus 6 tail zeros).
 * out: n decoded bits; the last 6 are the tail.
 * The encoder starts and ends in state 0.
 */
#include <stdint.h>
#include <stdlib.h>

#define NS 64
static const int G[3] = {0133, 0171, 0165};

static int parity(int x) { x ^= x >> 4; x ^= x >> 2; x ^= x >> 1; return x & 1; }

int viterbi(const float *llr, int n, uint8_t *out)
{
    float sign[NS][2][3], pm[NS], nm[NS];
    int prev[NS][2];
    uint8_t *dec = malloc((size_t)n * NS);
    if (!dec) return -1;

    /* State = the previous six inputs, newest in bit 5. */
    for (int ns = 0; ns < NS; ns++)
        for (int b = 0; b < 2; b++) {
            int p = ((ns << 1) | b) & 63;
            int reg = (((ns >> 5) & 1) << 6) | p;
            prev[ns][b] = p;
            for (int j = 0; j < 3; j++)
                sign[ns][b][j] = parity(reg & G[j]) ? -1.0f : 1.0f;
        }

    for (int s = 0; s < NS; s++) pm[s] = s ? -1e30f : 0.0f;

    for (int t = 0; t < n; t++) {
        const float *l = llr + 3 * t;
        uint8_t *d = dec + (size_t)t * NS;
        for (int ns = 0; ns < NS; ns++) {
            float m0 = pm[prev[ns][0]] + l[0] * sign[ns][0][0] + l[1] * sign[ns][0][1] + l[2] * sign[ns][0][2];
            float m1 = pm[prev[ns][1]] + l[0] * sign[ns][1][0] + l[1] * sign[ns][1][1] + l[2] * sign[ns][1][2];
            if (m1 > m0) { nm[ns] = m1; d[ns] = 1; } else { nm[ns] = m0; d[ns] = 0; }
        }
        for (int s = 0; s < NS; s++) pm[s] = nm[s];
    }

    int s = 0;
    for (int t = n - 1; t >= 0; t--) {
        out[t] = (uint8_t)((s >> 5) & 1);
        s = ((s << 1) | dec[(size_t)t * NS + s]) & 63;
    }
    free(dec);
    return 0;
}
