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
    }
}
