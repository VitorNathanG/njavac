public class ObjectsAsReferences {
    int id;
    static int made;

    ObjectsAsReferences(int id) {
        this.id = id;
        made++;
    }

    static String kind(Object o) {
        return "Object";
    }

    static String kind(ObjectsAsReferences o) {
        return "C";
    }

    static String kind(ObjectsAsReferences[] o) {
        return "C[]";
    }

    static String kind(Object[] o) {
        return "Object[]";
    }

    private int depth(int n) {
        return n == 0 ? id : new ObjectsAsReferences(id + n).depth(n - 1);
    }

    private final int secret() {
        return -id;
    }

    ObjectsAsReferences same() {
        return this;
    }

    ObjectsAsReferences[] pair(ObjectsAsReferences other) {
        return new ObjectsAsReferences[]{this, other};
    }

    static ObjectsAsReferences pick(boolean first, ObjectsAsReferences a, ObjectsAsReferences b) {
        return first ? a : b;
    }

    public static void main(String[] args) {
        boolean yes = args.length == 0;
        ObjectsAsReferences a = new ObjectsAsReferences(1);
        ObjectsAsReferences b = new ObjectsAsReferences(2);
        ObjectsAsReferences none = null;
        Object o = a;
        System.out.println((o == a) + " " + (a == o) + " " + (a != b) + " " + (none == null));
        System.out.println(kind(a) + " " + kind(o) + " " + kind(none));
        System.out.println(pick(yes, a, b).id + " " + pick(!yes, a, b).id);

        ObjectsAsReferences[] line = a.pair(b);
        Object[] objects = line;
        System.out.println(kind(line) + " " + kind(objects) + " " + (objects[1] == b));
        line[0].id += 10;
        System.out.println(a.id + " " + line.length + " " + line[1].secret());
        ObjectsAsReferences[][] grid = {line, {b}, null, new ObjectsAsReferences[2]};
        System.out.println(grid[0][1].id + " " + grid[1].length + " " + (grid[3][0] == null));
        Object[][] wide = grid;
        System.out.println(wide[1][0] == b);
        ObjectsAsReferences[] copy = line.clone();
        copy[0] = none;
        System.out.println(line[0] == a && copy[0] == null);

        System.out.println(kind(yes ? a : b) + " " + kind(yes ? a : "s") + " " + kind(yes ? null : a));
        System.out.println(kind(yes ? line : objects) + " " + kind(yes ? line : null));
        System.out.println(kind(yes ? line : new int[1]) + " " + kind(yes ? a : line));
        System.out.println((yes ? a : line) == a);
        System.out.println((yes ? line : new String[1])[0] == a);
        System.out.println((yes ? a : null).id);
        (yes ? a : b).id = 40;
        System.out.println(a.id + " " + b.id);
        System.out.println(line == (yes ? line : new int[0][]));
        System.out.println(a == (yes ? "s" : new int[1]));

        System.out.println(new ObjectsAsReferences(5).depth(4) + " " + made);
        System.out.println(a.same().same().same().id);
        ObjectsAsReferences walk = a;
        do {
            walk = walk.id > 42 ? null : new ObjectsAsReferences(walk.id + 1);
        } while (walk != null);
        System.out.println(made);
        objects[0] = "wrong";
    }
}
