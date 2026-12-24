import java.util.concurrent.locks.AbstractQueuedSynchronizer;

public class InnerClassOfLibrary extends AbstractQueuedSynchronizer {
    Object condition() {
        return new ConditionObject(); // error: NJS1001
    }
}
