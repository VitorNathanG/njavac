public class ObjectsInheritedMethods {
    int id;

    ObjectsInheritedMethods(int id) {
        this.id = id;
    }

    public String toString() {
        return id < 0 ? null : "#" + id;
    }

    public boolean equals(Object other) {
        System.out.print("equals ");
        return hashCode() == other.hashCode();
    }

    public final int hashCode() {
        return id * 31;
    }

    boolean equals(ObjectsInheritedMethods other) {
        System.out.print("typed ");
        return id == other.id;
    }

    boolean unqualified() {
        return equals("a") || equals(this) && toString().equals("#" + id);
    }

    protected void finalize() {
    }

    public Object clone() {
        return new ObjectsInheritedMethods(id + 1);
    }

    public static void main(String[] args) {
        boolean yes = args.length == 0;
        ObjectsInheritedMethods a = new ObjectsInheritedMethods(7);
        Object o = a;
        System.out.println(a.toString() + o.toString() + a.hashCode() + o.hashCode());
        System.out.println(a.equals(a) + " " + a.equals(o) + " " + o.equals(a) + " " + o.equals("b"));
        System.out.println(a.unqualified());
        System.out.println(a);
        System.out.println(o);
        System.out.println("" + a + o + new ObjectsInheritedMethods(-1));
        System.out.println(a.clone().toString() + a.clone());
        a.toString();
        a.hashCode();
        a.finalize();

        String s = "text";
        System.out.println(s.toString() + s.hashCode() + s.equals(o) + s.equals("te" + "xt"));
        System.out.println("lit".toString() + "lit".hashCode() + "lit".equals(null));
        o = s;
        System.out.println(o.toString() + o.hashCode() + o.equals(s));

        int[] array = {1};
        String[] strings = {"x"};
        System.out.println(array.equals(array) + " " + array.equals(strings));
        System.out.println(array.hashCode() == array.hashCode());
        System.out.println(array.toString().equals(array.toString()));
        System.out.println((yes ? array : strings).equals(array));
        System.out.println((yes ? array : strings).hashCode() == array.hashCode());
        System.out.println((yes ? array : strings).toString().equals(array.toString()));
        System.out.println((yes ? s : array).toString() + (yes ? s : array).hashCode());
        System.out.println((yes ? s : array).equals("text"));
        System.out.println((yes ? a : s).toString());
        o = null;
        System.out.println("" + o);
        o.toString();
    }
}
