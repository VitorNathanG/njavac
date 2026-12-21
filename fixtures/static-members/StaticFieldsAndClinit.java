public class StaticFieldsAndClinit {
    static byte defByte;
    static short defShort;
    static char defChar;
    static int defInt;
    static long defLong;
    static float defFloat;
    static double defDouble;
    static boolean defBool;

    static {
        System.out.println(defByte);
        System.out.println(defShort);
        System.out.println((int) defChar);
        System.out.println(defInt);
        System.out.println(defLong);
        System.out.println(defFloat);
        System.out.println(defDouble);
        System.out.println(defBool);

        // Qualified reads before textual declaration observe 0 for runtime/cyclic
        // and blank final fields, and inlined compile-time values for ConstantValue fields.
        System.out.println(StaticFieldsAndClinit.runtimeAfter);
        System.out.println(StaticFieldsAndClinit.RUNTIME_FINAL);
        System.out.println(StaticFieldsAndClinit.BF_BRANCH);
        System.out.println(StaticFieldsAndClinit.CONST_INT);
        System.out.println(StaticFieldsAndClinit.U1);
        System.out.println(readBlankBeforeInit());

        // Forward unqualified simple assignment is permitted by JLS 25 8.3.3.
        (fwdMutable) = 123;

        long siblingSlotA = 10L;
        System.out.println(siblingSlotA);
    }

    static int fwdMutable;
    static int runtimeAfter = recordOrder(1);
    static final int RUNTIME_FINAL = recordOrder(2);

    public static int visPub = 1;
    private static int visPriv = 2;
    protected static int visProt = 3;
    static int visPkg = 4;

    static int m1 = 10, m2 = m1 + 20;

    static final byte CONST_BYTE = 100 + 20;
    static final byte CONST_BYTE_MIN = -128;
    static final short CONST_SHORT = 1000 * 30;
    static final short CONST_SHORT_MIN = -32768;
    static final char CONST_CHAR = 65;
    static final int CONST_INT = 777;
    static final int CONST_INT_MIN = -2147483648;
    static final long CONST_LONG_MIN = -9223372036854775808L;
    static final float NEG_ZERO_F = -0.0f;
    static final double NEG_ZERO_D = -0.0;
    static final float INF_F = 1.0f / 0.0f;
    static final double NEG_INF_D = -1.0 / 0.0;
    static final float NAN_F = 0.0f / 0.0f;
    static final double NAN_D = 0.0 / 0.0;
    static final int FWD_A = StaticFieldsAndClinit.FWD_B + 1;
    static final int FWD_B = 10;
    static final double COND_D = (true ? 1 : 2.0) / 2;
    static final boolean TRUE_CONST = true;

    static final int CA = StaticFieldsAndClinit.CB + 1;
    static final int CB = StaticFieldsAndClinit.CA + 1;

    static final int U1 = true ? 1 : StaticFieldsAndClinit.U2;
    static final int U2 = StaticFieldsAndClinit.U1 + 1;

    static int triggerEarly = (BF_EARLY = 77);
    static final int BF_EARLY;
    static final int BF_BRANCH;
    static final int BF_LOOP;
    static final int BF_PAREN;

    static {
        long siblingSlotB = 20L;
        System.out.println(siblingSlotB);
        System.out.println(BF_EARLY);

        if (m1 < m2) {
            BF_BRANCH = 50;
        } else {
            BF_BRANCH = 60;
        }
        while (true) {
            BF_LOOP = 70;
            break;
        }
        (BF_PAREN) = 88;
        L: {
            break L;
        }
    }

    static {
        System.out.println(BF_BRANCH + BF_LOOP + BF_PAREN);
    }

    static int qMut;
    static int chainA;
    static int chainB;
    static int shadowed = 400;
    static boolean boolField = true;
    static int orderField = 5;
    static byte wrapByte = 127;
    static short wrapShort = 32767;
    static char wrapChar = 65535;
    static long longField = 100L;
    static float floatField = 2.25f;
    static double doubleField = 1.5;

    static int recordOrder(int v) {
        System.out.println(900 + v);
        return v * 10;
    }

    static int readBlankBeforeInit() {
        return BF_BRANCH;
    }

    static void testShadowing(int shadowed) {
        System.out.println(shadowed);
        System.out.println(StaticFieldsAndClinit.shadowed);
        {
            int visPub = 999;
            System.out.println(visPub);
            System.out.println(StaticFieldsAndClinit.visPub);
        }
    }

    public static void main(String[] args) {
        System.out.println(fwdMutable);
        System.out.println(runtimeAfter);
        System.out.println(RUNTIME_FINAL);
        System.out.println(visPub + visPriv + visProt + visPkg);
        System.out.println(m1 + m2);
        System.out.println(CONST_BYTE);
        System.out.println(CONST_BYTE_MIN);
        System.out.println(CONST_SHORT);
        System.out.println(CONST_SHORT_MIN);
        System.out.println(CONST_CHAR);
        System.out.println(CONST_INT_MIN);
        System.out.println(CONST_LONG_MIN);
        System.out.println(NEG_ZERO_F);
        System.out.println(NEG_ZERO_D);
        System.out.println(INF_F);
        System.out.println(NEG_INF_D);
        System.out.println(NAN_F);
        System.out.println(NAN_D);
        System.out.println(FWD_A);
        System.out.println(COND_D);
        System.out.println(CA);
        System.out.println(CB);
        System.out.println(U1);
        System.out.println(U2);
        System.out.println(triggerEarly);

        int daFromConst;
        if (StaticFieldsAndClinit.TRUE_CONST) {
            daFromConst = 333;
        }
        System.out.println(daFromConst);

        switch (FWD_A) {
            case StaticFieldsAndClinit.FWD_A:
                System.out.println(1111);
                break;
            default:
                System.out.println(0);
                break;
        }

        (StaticFieldsAndClinit.qMut) = 10;
        ++(StaticFieldsAndClinit.qMut);
        (StaticFieldsAndClinit.qMut) += 5;
        System.out.println(qMut);

        testShadowing(42);

        if (boolField) {
            System.out.println(1);
        }
        if (StaticFieldsAndClinit.boolField) {
            System.out.println(2);
        }
        boolField &= false;
        System.out.println(boolField);
        if (!StaticFieldsAndClinit.boolField) {
            System.out.println(3);
        }
        boolField |= true;
        System.out.println(boolField);
        boolField ^= true;
        System.out.println(boolField);

        chainA = chainB = 73;
        System.out.println(chainA + chainB * 10);
        boolean sc = (chainA == 73) && ((chainB += 7) == 80);
        System.out.println(sc);
        System.out.println(chainB);
        boolean scSkip = (chainA == 73) || ((chainB += 100) == 0);
        System.out.println(scSkip);
        System.out.println(chainB);
        int ternMut = sc ? (chainA += 2) : (chainB += 999);
        System.out.println(ternMut);
        System.out.println(chainA);
        System.out.println(chainB);

        int orderResult = orderField += (orderField = 100);
        System.out.println(orderResult);
        System.out.println(orderField);

        System.out.println(wrapByte++);
        System.out.println(wrapByte);
        System.out.println(++wrapShort);
        System.out.println(++wrapChar + 0);
        System.out.println(--wrapChar + 0);

        longField++;
        ++longField;
        System.out.println(longField++);
        System.out.println(++longField);

        floatField += 1.5f;
        System.out.println(floatField);
        floatField++;
        System.out.println(floatField);
        System.out.println(floatField--);
        System.out.println(--floatField);

        doubleField++;
        System.out.println(doubleField);
        --doubleField;
        System.out.println(doubleField);
        System.out.println(doubleField++);
        System.out.println(++doubleField);
    }
}
