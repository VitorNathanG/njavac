public class ObjectsCreation {
    int a;
    String how;
    ObjectsCreation inner;

    public ObjectsCreation() {
        how = "none";
    }

    protected ObjectsCreation(int x) {
        super();
        a = x;
        how = "int";
    }

    ObjectsCreation(long x) {
        a = (int) x;
        how = "long";
    }

    private ObjectsCreation(double x) {
        a = (int) x;
        how = "double";
    }

    ObjectsCreation(Object o) {
        how = "Object";
    }

    ObjectsCreation(String s) {
        how = "String " + s;
    }

    ObjectsCreation(ObjectsCreation inner, int a) {
        this.inner = inner;
        this.a = a;
        how = "pair";
        if (a < 0) {
            return;
        }
        how += "+";
    }

    static int arg(String name, int value) {
        System.out.print(name + " ");
        return value;
    }

    ObjectsCreation show() {
        System.out.println(how + " " + a);
        return this;
    }

    public static void main(String[] args) {
        boolean yes = args.length == 0;
        byte b = 7;
        new ObjectsCreation().show();
        new ObjectsCreation(b).show();
        new ObjectsCreation('c').show();
        new ObjectsCreation(5L).show();
        new ObjectsCreation(2.5f).show();
        new ObjectsCreation("s").show();
        new ObjectsCreation(args).show();
        new ObjectsCreation(new ObjectsCreation(1).show(), -1).show();

        // Branches while one or two objects are uninitialized.
        new ObjectsCreation(yes ? 1 : 2).show();
        ObjectsCreation nested = new ObjectsCreation(new ObjectsCreation(1), yes ? 1 : 2);
        nested.inner.show();
        nested.show();
        new ObjectsCreation(
                new ObjectsCreation(yes ? nested : new ObjectsCreation(yes ? 3 : 4), yes ? 5 : 6),
                yes && nested.a > 0 ? 7 : 8).show().inner.show().inner.show();
        ObjectsCreation first = new ObjectsCreation(yes ? 10 : 20);
        ObjectsCreation second = new ObjectsCreation(yes ? 30 : 40);
        System.out.println(first.a + " " + second.a);
        new ObjectsCreation(new ObjectsCreation(arg("x", 1)), arg("y", 2)).show();

        // The value of a creation used as a statement is dropped.
        new ObjectsCreation(arg("z", 3));
        System.out.println();
        new Object();
        Object plain = new Object();
        System.out.println(plain != new Object() && plain.equals(plain) && plain != null);
        System.out.println(new Object() == new Object());
        for (int i = 0; i < 3; i++) {
            nested = new ObjectsCreation(nested, i % 2 == 0 ? i : -i);
        }
        nested.show().inner.show().inner.show();
    }
}
