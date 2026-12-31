import ways.Leaf;
import ways.Tree;

/** The type variable is a subtype of `Cell<Leaf>` and of `Cell` of itself. */
public class SelectedByInterfaceBounds {
    public static void main(String[] args) {
        // The type variable is more specific than `Leaf`.
        System.out.println(Tree.over(Tree.ofLeaf().top().of(null)));
        System.out.println(Tree.over(Tree.ofLeaf().top().all()));
        // Only the method with `Leaf` applies.
        Leaf leaf = Tree.ofLeaf().top();
        System.out.println(Tree.over(Tree.ofLeaf().top().of(leaf)));
    }
}
