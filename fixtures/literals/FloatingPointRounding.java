public class FloatingPointRounding {
    static void print(String name, float value) {
        System.out.println(name + " " + Integer.toHexString(Float.floatToRawIntBits(value)));
    }

    static void print(String name, double value) {
        System.out.println(name + " " + Long.toHexString(Double.doubleToRawLongBits(value)));
    }

    public static void main(String[] args) {
        print("single rounding to float", 1.00000017881393432617187499f);
        print("just below the limit of float", 3.4028235677973366e38f);
        print("smallest float", 7.006492321624086e-46f);
        print("smallest double", 2.4703282292062328e-324);
        print("zero", 0e99999999999999999999);
        print("zero with a negative exponent", 0.00e-99999999999999999999f);
        print("0x1.8p1", 0x1.8p1);
        print("0X.8P0", 0X.8P0);
        print("0x1.p0", 0x1.p0);
        print("0xap+3d", 0xap+3d);
        print("0x1p-1F", 0x1p-1F);
        print("0x1.f_ffp1_0", 0x1.f_ffp1_0);
        print("0x1.fffffep127f", 0x1.fffffep127f);
        print("0x1p-149f", 0x1p-149f);
        print("0x1.fffffffffffffp1023", 0x1.fffffffffffffp1023);
        print("0x1p-1074", 0x1p-1074);
        print("0x1.000001p0f", 0x1.000001p0f);
        print("0x1.000003p0f", 0x1.000003p0f);
        print("0x1.0000010000000000000001p0f", 0x1.0000010000000000000001p0f);
        print("0x1.000002ffffffffffffp0f", 0x1.000002ffffffffffffp0f);
        print("0x1.00000000000008p0", 0x1.00000000000008p0);
        print("0x1.00000000000018p0", 0x1.00000000000018p0);
        print("0x1.000000000000080000000001p0", 0x1.000000000000080000000001p0);
        print("0x1.00000000000017ffffffffp0", 0x1.00000000000017ffffffffp0);
        print("0x1.8p-149f", 0x1.8p-149f);
        print("0x2.8p-149f", 0x2.8p-149f);
        print("0x1.7fffffffffffffffp-149f", 0x1.7fffffffffffffffp-149f);
        print("0x1.7fffffffffffffffp-1074", 0x1.7fffffffffffffffp-1074);
        print("0x1.000001p-150f", 0x1.000001p-150f);
        print("0x1.8p-1074", 0x1.8p-1074);
        print("0x2.8p-1074", 0x2.8p-1074);
        print("0x1.0000000000001p-1075", 0x1.0000000000001p-1075);
        print("0x0.ffffffp-126f", 0x0.ffffffp-126f);
        print("0x0.fffffffffffff8p-1022", 0x0.fffffffffffff8p-1022);
        print("0x1.fffffefffp127f", 0x1.fffffefffp127f);
        print("0x1.fffffffffffff7p1023", 0x1.fffffffffffff7p1023);
        print("0x0p99999999999999999999", 0x0p99999999999999999999);
        print("0x0.0p-99999999999999999999f", 0x0.0p-99999999999999999999f);
        print("0x0.008p9", 0x0.008p9);
        print("0x1000p-12f", 0x1000p-12f);
    }
}
