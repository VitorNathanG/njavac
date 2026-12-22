public class ObjectsInitializerZero {
    int trigger = fill();
    int i = 0;
    long l = 0L;
    double d = 0.0;
    boolean z = false;
    String s = null;
    ObjectsInitializerZero o = null;
    int kept;

    int fill() {
        i = 1;
        l = 2;
        d = 3;
        z = true;
        s = "s";
        o = this;
        kept = 4;
        return 5;
    }

    public static void main(String[] args) {
        ObjectsInitializerZero x = new ObjectsInitializerZero();
        System.out.println(x.trigger + " " + x.i + " " + x.l + " " + x.d + " " + x.z);
        System.out.println(x.s + " " + x.o + " " + x.kept);
    }
}
