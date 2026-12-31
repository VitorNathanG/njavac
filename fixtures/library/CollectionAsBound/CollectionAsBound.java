import sized.Batch;

public class CollectionAsBound {
    public static void main(String[] args) {
        System.out.println(Batch.texts().values.size());
        System.out.println(Batch.texts().values.get(1).length());
        System.out.println(Batch.texts().values.isEmpty());
        System.out.println(Batch.texts().values.toString());
        System.out.println(Batch.texts().values.equals(null));
    }
}
