import bounds.Failing;
import bounds.Node;
import bounds.Shelf;

public class BoundsWithOwnVariable {
    public static void main(String[] args) {
        int value = Shelf.integers().get();
        System.out.println(value + Shelf.integers().value);
        System.out.println(Shelf.integers().get().compareTo(4));
        System.out.println(Shelf.integers().get() > 4);
        System.out.println(Shelf.isBelow(Shelf.integers().get(), 6));
        for (int item : Shelf.integers().values) {
            System.out.println(item);
        }
        System.out.println(Shelf.integers().values[1].hashCode());
        System.out.println(Shelf.integers().kind());
        Shelf.integers().put(null);

        System.out.println(Shelf.texts().get().length());
        System.out.println(Shelf.texts().get().compareTo("sext"));
        System.out.println(Shelf.texts().get() + "s");
        System.out.println(Shelf.texts().value += "s");
        System.out.println(Shelf.any().value += "s");
        System.out.println(Shelf.texts().kind(null, null));

        System.out.println(Node.leaves().next().twice());
        System.out.println(Node.leaves().next().next().size);
        System.out.println(Node.leaves().next.next.name());

        System.out.println(Failing.task().failure.rate(null));
        System.out.println(Failing.task().failure.rate(Failing.task().failure));
        try {
            Failing.task().run();
        } catch (Failing.Failure e) {
            System.out.println(e.getMessage());
        }
        try {
            throw Failing.task().failure;
        } catch (Failing.Failure e) {
            System.out.println(e.rate(e));
        }
    }
}
