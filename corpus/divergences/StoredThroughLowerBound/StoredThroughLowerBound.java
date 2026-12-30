import stored.Apple;
import stored.Berry;
import stored.Red;
import stored.Source;

public class StoredThroughLowerBound {
    public static void main(String[] args) {
        boolean isFirst = args.length == 0;
        // The element has the type `Red & Blue`, and the stored object is neither.
        (isFirst ? (Apple[]) Source.ANY.apples.array : new Berry[1])[0] =
                Source.ANY.mixed; // javac: error
        System.out.println(Source.ANY.apples.array[0]);
        System.out.println(
                ((isFirst ? (Apple[]) Source.ANY.apples.array : new Berry[1])[0]
                                = Source.ANY.mixed)
                        instanceof Red);
        Object value =
                (Red)
                        ((isFirst ? (Apple[]) Source.ANY.apples.array : new Berry[1])[0]
                                = Source.ANY.mixed);
        System.out.println(value);
        try {
            Red red =
                    (isFirst ? (Apple[]) Source.ANY.apples.array : new Berry[1])[0]
                            = Source.ANY.mixed;
            System.out.println(red);
        } catch (ClassCastException e) {
            System.out.println("not red");
        }
    }
}
