import outside.Tasks;

public class CastToInterfaceBound {
    public static void main(String[] args) {
        try {
            Tasks.number().task().set(1);
        } catch (ClassCastException e) {
            System.out.println("argument");
        }
        try {
            Tasks.number().task().value = 1;
        } catch (ClassCastException e) {
            System.out.println("field");
        }
        // The first of several bounds counts.
        try {
            Tasks.thread().textTask().set(new Thread());
        } catch (ClassCastException e) {
            System.out.println("first bound");
        }
        // The declaration is in a superclass, with a bound that is not the first one here.
        try {
            Tasks.text().namedTask().set("a");
        } catch (ClassCastException e) {
            System.out.println("superclass");
        }
    }
}
