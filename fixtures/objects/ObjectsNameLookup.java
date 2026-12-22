public class ObjectsNameLookup {
    static final int K = 1;
    static int count = 2;
    static String log = "";
    int v = 3;
    ObjectsNameLookup out;

    ObjectsNameLookup() {
    }

    // A method may have the name of its class.
    int ObjectsNameLookup() {
        return v + 1;
    }

    void println(int x) {
        log += "int " + x + ";";
    }

    void println(String x) {
        log += "String " + x + ";";
    }

    static int hidden(int count) {
        int ObjectsNameLookup = count;
        return ObjectsNameLookup + count;
    }

    static void variableNamedLikeTheClass() {
        ObjectsNameLookup ObjectsNameLookup = new ObjectsNameLookup();
        ObjectsNameLookup.v = 5;
        ObjectsNameLookup.count += ObjectsNameLookup.v;
        System.out.println(ObjectsNameLookup.ObjectsNameLookup());
        ObjectsNameLookup = null;
        System.out.println(ObjectsNameLookup.K + " " + ObjectsNameLookup.count);
    }

    static void variableNamedSystem(ObjectsNameLookup System) {
        System.out = System;
        System.println(1);
        System.out.println("two");
        System.out.println(3);
        System.out.out.out.println("four");
        System.count++;
    }

    void shadowed(int v) {
        this.v = v;
        v = 50;
        int log = 1;
        System.out.println(this.v + " " + v + " " + log + " " + ObjectsNameLookup.log);
    }

    public static void main(String[] args) {
        System.out.println(hidden(4));
        variableNamedLikeTheClass();
        variableNamedSystem(new ObjectsNameLookup());
        System.out.println(log);
        new ObjectsNameLookup().shadowed(15);
        System.out.println(count);
    }
}
