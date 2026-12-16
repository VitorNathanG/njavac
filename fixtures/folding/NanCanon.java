// NaN canonicalization and signed-zero preservation in float and double constants.
public class NanCanon {
    public static void main(String[] args) {
        float f0 = -(0.0f / 0.0f);
        double d0 = -(10.0 % 0.0);
        float f1 = -0.0f;
        double d1 = -0.0;
        System.out.println(f0);
        System.out.println(d0);
        System.out.println(f1);
        System.out.println(d1);
        System.out.println(f0 == f0);
        System.out.println(d0 == d0);
    }
}
