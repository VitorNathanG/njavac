// Floating-point zero-divisor division and remainder constant folding across
// direct values, implicit NaN narrowing, and definite assignment.
public class FloatZeroConst {
    public static void main(String[] args) {
        System.out.println(1.0f / 0.0f);
        System.out.println(1.0f / -0.0f);
        System.out.println(1.0 / 0.0);
        System.out.println(1.0 / -0.0);
        System.out.println(0.0f / 0.0f);
        System.out.println(0.0 / 0.0);
        System.out.println(1.0f % 0.0f);
        System.out.println(1.0 % 0.0);

        byte bf = (int) (0.0f / 0.0f);
        byte bd = (int) (0.0 / 0.0);
        byte br = (int) (1.0f % 0.0f);
        byte dr = (int) (1.0 % 0.0);
        System.out.println(bf);
        System.out.println(bd);
        System.out.println(br);
        System.out.println(dr);

        int d0;
        if ((1.0f / 0.0f) > 1.0e38f) { d0 = 1; }
        System.out.println(d0);
        int d1;
        if ((1.0f / -0.0f) < -1.0e38f) { d1 = 2; }
        System.out.println(d1);
        int d2;
        if ((1.0 / 0.0) > 1.0e308) { d2 = 3; }
        System.out.println(d2);
        int d3;
        if ((1.0 / -0.0) < -1.0e308) { d3 = 4; }
        System.out.println(d3);
        int d4;
        if ((0.0f / 0.0f) != (0.0f / 0.0f)) { d4 = 5; }
        System.out.println(d4);
        int d5;
        if ((0.0 / 0.0) != (0.0 / 0.0)) { d5 = 6; }
        System.out.println(d5);
        int d6;
        if ((1.0f % 0.0f) != (1.0f % 0.0f)) { d6 = 7; }
        System.out.println(d6);
        int d7;
        if ((1.0 % 0.0) != (1.0 % 0.0)) { d7 = 8; }
        System.out.println(d7);
    }
}
