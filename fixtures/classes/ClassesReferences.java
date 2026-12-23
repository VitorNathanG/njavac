public class ClassesReferences {
    static String kind(Object o) {
        return "Object";
    }

    static String kind(ReferenceApple[] a) {
        return "ReferenceApple[]";
    }

    static String kind(ReferenceApple a) {
        return "ReferenceApple";
    }

    static String kind(ReferencePear p) {
        return "ReferencePear";
    }

    static Object choose(boolean apple) {
        return apple ? new ReferenceApple(1) : new ReferencePear(2);
    }

    static Object[] chooseArray(int n) {
        ReferenceApple[] apples = {new ReferenceApple(3), null};
        ReferencePear[][] pears = {{new ReferencePear(4)}, {}, null};
        Object[] result = n == 0 ? apples : pears;
        return n == 2 ? new ReferencePear[n] : result;
    }

    public static void main(String[] args) {
        ReferenceApple apple = new ReferenceApple(5);
        ReferencePear pear = new ReferencePear(6);
        System.out.println(kind(apple) + kind(pear) + kind(apple.next) + kind(apple.row));
        System.out.println(kind(args.length == 0 ? apple : pear) + choose(true) + choose(false));
        System.out.println(chooseArray(0).length + " " + chooseArray(1).length + " " + chooseArray(2)[1]);

        apple.row = new ReferenceApple[] {apple, new ReferenceApple(7)};
        apple.row[1].next = pear;
        apple.row[1].next.grid = new ReferenceApple[2][1];
        pear.grid[1][0] = apple.row[1];
        pear.grid[1][0].weight *= 3;
        System.out.println(apple.row[1].weight + " " + pear.grid[1][0].next.grid[1][0]);
        Object o = pear;
        System.out.println((o == pear) + " " + (o == apple) + " " + (pear.grid[0][0] == null));
        String text = "";
        for (int i = 0; i < 3; i++) {
            text += i % 2 == 0 ? apple : pear;
        }
        System.out.println(text);
    }
}

class ReferenceApple {
    int weight;
    ReferencePear next;
    ReferenceApple[] row;

    ReferenceApple(int weight) {
        this.weight = weight;
    }

    public String toString() {
        return "apple" + weight;
    }
}

class ReferencePear {
    ReferenceApple[][] grid;
    int weight;

    ReferencePear(int weight) {
        this.weight = weight;
    }

    public String toString() {
        return "pear" + weight;
    }
}
