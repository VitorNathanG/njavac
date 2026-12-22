public class ObjectsStaticThroughExpression {
    static int calls;
    static int x = 1;
    static long w = 2;
    static double d = 3;
    static String s = "s";
    static final int K = 40;
    static final long L = 41L;
    static final String T = "text";
    static final boolean Z = true;
    static final boolean F = false;
    static final byte B = 5;
    static final double D = 1.5;

    int own = 9;

    static ObjectsStaticThroughExpression nothing(String name) {
        System.out.print(name + calls++ + " ");
        return null;
    }

    static int twice(int v) {
        System.out.print("call ");
        return 2 * v;
    }

    static int rhs(int v) {
        System.out.print("r ");
        return v;
    }

    void inside() {
        this.x += 1;
        System.out.println(this.x + " " + this.K + " " + this.T + " " + this.twice(3));
        int y = (this).K + own;
        System.out.println(y);
    }

    public static void main(String[] args) {
        ObjectsStaticThroughExpression n = null;
        System.out.println(n.x + " " + n.w + " " + n.d + " " + n.s);
        n.x = 5;
        n.w = 6;
        n.x += 7;
        n.w -= 1;
        n.d *= 2;
        n.s += "!";
        n.x++;
        --n.w;
        System.out.println(x + " " + w + " " + d + " " + s);
        System.out.println(n.x++ + ++n.x);
        System.out.println(n.twice(4));
        n.twice(5);
        System.out.println();
        System.out.println(nothing("a").x);
        nothing("b").x = rhs(3);
        System.out.println(nothing("c").w = rhs(4));
        System.out.println(nothing("d").w += rhs(5));
        nothing("e").s += rhs(6);
        nothing("f").x++;
        System.out.println(nothing("g").d-- + " " + --nothing("h").x);
        System.out.println(nothing("i").twice(rhs(7)));
        System.out.println(x + " " + w + " " + d + " " + s);

        // A constant selected through an expression still evaluates the expression.
        System.out.println(nothing("k").K);
        System.out.println(nothing("k").L + " " + nothing("k").D);
        System.out.println(nothing("k").T + nothing("k").B);
        if (nothing("k").Z) {
            System.out.println("Z");
        }
        System.out.println(nothing("k").Z ? 1 : 2);
        System.out.println(nothing("k").F);
        int sum = nothing("k").K + nothing("k").K * 2;
        System.out.println(sum);
        System.out.println(new ObjectsStaticThroughExpression().K);
        (true ? n : new ObjectsStaticThroughExpression()).x = 8;
        System.out.println(x);
        new ObjectsStaticThroughExpression().inside();
    }
}
