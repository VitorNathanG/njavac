import rawsuper.Values;

/** A chain of conversions cannot have both `Mid<Integer>` and `List<String>`. */
public class RawSuperclassOfArguments {
    public static void main(String[] args) {
        System.out.println(Values.over(Values.mid()));
        System.out.println(Values.any(Values.mid()));
        System.out.println(Values.over(new Values.Below()));
        // No type before the raw one has type arguments.
        System.out.println(Values.over(new Values.Mid()));
        System.out.println(Values.over(new Values.Raws()));
        System.out.println(Values.over(new Values.Direct()));
        // The type parameter and its bound are between the two, without `Typed<Integer>`.
        System.out.println(Values.bounded().over(new Values.BelowRaws()));
        // An array type has none.
        System.out.println(Values.arrays(Values.array()));
    }
}
