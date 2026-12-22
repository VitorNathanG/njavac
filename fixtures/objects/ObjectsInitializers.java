public class ObjectsInitializers {
    static int count;
    static int before = 3;

    int early = peek();
    boolean branch = early == 0 && before > 2;
    int chosen = branch ? 1 : 2;
    String text = "n" + chosen + (branch ? "y" : "n");
    long wide = 1L << 40;
    double ratio = branch ? 0.5 : 1.5;
    int[] array = {chosen, 2, 3};
    int[][] grid = {{1}, {chosen, before}};
    int forward = this.last;
    ObjectsInitializers self = this;
    int first = 1, second = first + 1, third;
    int last = 77;
    int assigned = (later = 4) + 1;
    int later;
    static int staticLater;

    static {
        staticLater = 6;
    }

    int usesStatic = staticLater + ++count;
    int reset;
    int resetByInitializer = reset = 8;

    ObjectsInitializers() {
        System.out.println("none");
    }

    ObjectsInitializers(int p) {
        int local = p > 0 ? 100 : 200;
        System.out.println("int " + local + " " + p);
        chosen += local;
    }

    ObjectsInitializers(long p, double q, String r) {
        super();
        long local = p;
        System.out.println(local + " " + q + " " + r + (q > 1 ? "big" : "small"));
        third = 33;
    }

    int peek() {
        return last + chosen + (text == null ? 0 : 1000);
    }

    void show() {
        System.out.println(early + " " + branch);
        System.out.println(chosen + " " + text + " " + wide + " " + ratio + " " + array[0]);
        System.out.println(grid[1][0] + " " + grid[1][1] + " " + forward + " " + (self == this));
        System.out.println(first + " " + second + " " + third + " " + last + " " + assigned);
        System.out.println(later + " " + usesStatic + " " + reset + " " + resetByInitializer);
        System.out.println(peek());
    }

    public static void main(String[] args) {
        new ObjectsInitializers().show();
        new ObjectsInitializers(-1).show();
        new ObjectsInitializers(1).show();
        before = 0;
        new ObjectsInitializers(5L, 2.5, "r").show();
        System.out.println(count);
    }
}
